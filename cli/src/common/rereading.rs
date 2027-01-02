use std::collections::hash_map::Entry;
use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};

use crate::common::attribution::NewPieces;
use crate::common::raw_lines::LineDecompressor;
use crate::common::transcript_records::{
    AssistantRecord, ContentBlock, TextPart, UserRecord, WrittenInput,
};

const TOOL_RESULT_PIECE: &str = "tool result";
const TOOL_INPUT_PIECE: &str = "tool input";
const TOOLS_WHOSE_INPUT_IS_FILE_TEXT: [&str; 3] = ["Edit", "Write", "MultiEdit"];
const KEY_BEFORE_THE_FIRST_LINE: i64 = 0;
const PASSAGE_HASH_KEY: &[u8; 32] = b"reeve: a line and the one before";
const PLACES_SEEN: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Reader {
    reader_number: i64,
    context_number: u32,
}

#[derive(Clone, Copy)]
enum SeenBefore {
    StillInContext = 0,
    InAnEarlierContext = 1,
    ReadByAnotherAgent = 2,
    WrittenByAnotherAgent = 3,
}

struct TextEntering {
    at_ms: i64,
    is_a_tool_result: bool,
    tool_call_id: String,
    reader: Reader,
    record_id: i64,
}

struct SeenContext {
    context_number: u32,
    is_new: bool,
}

struct SeenText<'database> {
    connection: &'database Connection,
    session_number: i64,
    holds_the_whole_session: bool,
    contexts: HashMap<(i64, i64), Option<SeenContext>>,
    first_written_by_an_agent: HashMap<i64, Option<bool>>,
}

impl SeenText<'_> {
    fn seen_before(&mut self, key: i64, reader: Reader) -> Result<Option<SeenBefore>, String> {
        if let Some(earlier) = self.context_of(key, reader.reader_number)? {
            return Ok(Some(if earlier == reader.context_number {
                SeenBefore::StillInContext
            } else {
                SeenBefore::InAnEarlierContext
            }));
        }
        Ok(self
            .was_first_written_by_an_agent(key)?
            .map(|was_first_written_by_an_agent| {
                if was_first_written_by_an_agent {
                    SeenBefore::WrittenByAnotherAgent
                } else {
                    SeenBefore::ReadByAnotherAgent
                }
            }))
    }

    fn context_of(&mut self, key: i64, reader_number: i64) -> Result<Option<u32>, String> {
        let seen = match self.contexts.entry((key, reader_number)) {
            Entry::Occupied(seen) => seen.into_mut(),
            Entry::Vacant(not_looked_up) => {
                let context_number: Option<u32> = if self.holds_the_whole_session {
                    None
                } else {
                    self.connection
                        .prepare_cached(
                            "SELECT context_number FROM seen_text
                             WHERE session_number = ?1 AND text_key = ?2 AND reader_number = ?3",
                        )
                        .and_then(|mut statement| {
                            statement
                                .query_row(
                                    params![self.session_number, key, reader_number],
                                    |row| row.get(0),
                                )
                                .optional()
                        })
                        .map_err(describe_failure)?
                };
                not_looked_up.insert(context_number.map(|context_number| SeenContext {
                    context_number,
                    is_new: false,
                }))
            }
        };
        Ok(seen.as_ref().map(|seen| seen.context_number))
    }

    fn was_first_written_by_an_agent(&mut self, key: i64) -> Result<Option<bool>, String> {
        if let Some(known) = self.first_written_by_an_agent.get(&key) {
            return Ok(*known);
        }
        let was_first_written_by_an_agent = if self.holds_the_whole_session {
            None
        } else {
            self.connection
                .prepare_cached(
                    "SELECT was_first_written_by_an_agent FROM seen_text
                     WHERE session_number = ?1 AND text_key = ?2 LIMIT 1",
                )
                .and_then(|mut statement| {
                    statement
                        .query_row(params![self.session_number, key], |row| row.get(0))
                        .optional()
                })
                .map_err(describe_failure)?
        };
        self.first_written_by_an_agent
            .insert(key, was_first_written_by_an_agent);
        Ok(was_first_written_by_an_agent)
    }

    fn note(
        &mut self,
        key: i64,
        reader: Reader,
        was_written_by_the_agent: bool,
    ) -> Result<(), String> {
        if self.context_of(key, reader.reader_number)? == Some(reader.context_number) {
            return Ok(());
        }
        if self.was_first_written_by_an_agent(key)?.is_none() {
            self.first_written_by_an_agent
                .insert(key, Some(was_written_by_the_agent));
        }
        self.contexts.insert(
            (key, reader.reader_number),
            Some(SeenContext {
                context_number: reader.context_number,
                is_new: true,
            }),
        );
        Ok(())
    }

    fn keep(self) -> Result<(), String> {
        let mut new_contexts: Vec<((i64, i64), u32)> = self
            .contexts
            .iter()
            .filter_map(|(place, seen)| {
                seen.as_ref()
                    .filter(|seen| seen.is_new)
                    .map(|seen| (*place, seen.context_number))
            })
            .collect();
        new_contexts.sort_unstable();
        let mut keep_context = self
            .connection
            .prepare_cached(
                "INSERT INTO seen_text (session_number, text_key, reader_number, context_number, was_first_written_by_an_agent)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(session_number, text_key, reader_number) DO UPDATE SET context_number = excluded.context_number",
            )
            .map_err(describe_failure)?;
        for ((key, reader_number), context_number) in new_contexts {
            let was_first_written_by_an_agent = self
                .first_written_by_an_agent
                .get(&key)
                .copied()
                .flatten()
                .unwrap_or(false);
            keep_context
                .execute(params![
                    self.session_number,
                    key,
                    reader_number,
                    context_number,
                    was_first_written_by_an_agent
                ])
                .map_err(describe_failure)?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct ResultReread {
    text_bytes: u64,
    line_bytes_seen: [u64; PLACES_SEEN],
    passage_bytes_seen: [u64; PLACES_SEEN],
}

pub fn measure_rereading(
    connection: &Connection,
    session_id: &str,
    new_pieces: &[NewPieces],
) -> Result<(), String> {
    let starts_over = new_pieces.iter().any(|pieces| pieces.started_over);
    if starts_over {
        forget_what_was_compared(connection, session_id)?;
    }
    let texts_entering = if starts_over {
        texts_not_compared_yet(connection, session_id, None)?
    } else {
        let mut texts_entering = Vec::new();
        for pieces in new_pieces {
            texts_entering.extend(texts_not_compared_yet(
                connection,
                session_id,
                Some(pieces),
            )?);
        }
        texts_entering
    };
    if texts_entering.is_empty() {
        return Ok(());
    }
    compare_in_order(connection, session_id, texts_entering)
}

fn compare_in_order(
    connection: &Connection,
    session_id: &str,
    mut texts_entering: Vec<TextEntering>,
) -> Result<(), String> {
    texts_entering.sort_by(|first, second| {
        (first.at_ms, first.is_a_tool_result, &first.tool_call_id).cmp(&(
            second.at_ms,
            second.is_a_tool_result,
            &second.tool_call_id,
        ))
    });
    let raw_lines = LineDecompressor::default();
    let mut seen_text = load_seen_text(connection, session_id)?;
    let mut mark_as_compared = connection
        .prepare_cached(
            "INSERT INTO compared_tool_call (tool_call_id, is_a_tool_result) VALUES (?1, ?2)",
        )
        .map_err(describe_failure)?;
    for text_entering in texts_entering {
        mark_as_compared
            .execute(params![
                text_entering.tool_call_id,
                text_entering.is_a_tool_result
            ])
            .map_err(describe_failure)?;
        let Some(text) = raw_lines
            .line_of_a_record(connection, text_entering.record_id)?
            .and_then(|line| text_that_entered(&line, &text_entering))
        else {
            continue;
        };
        let mut reread = ResultReread::default();
        let mut keys_to_note: Vec<i64> = Vec::new();
        let mut line_key_before = KEY_BEFORE_THE_FIRST_LINE;
        for line in text.lines().map(line_without_its_number) {
            if line.is_empty() {
                continue;
            }
            let line_key = key_of_a_line(line);
            let passage_key = key_of_a_passage(line_key_before, line_key);
            line_key_before = line_key;
            let line_bytes = line.len() as u64;
            reread.text_bytes += line_bytes;
            if let Some(seen_before) = seen_text.seen_before(line_key, text_entering.reader)? {
                reread.line_bytes_seen[seen_before as usize] += line_bytes;
            }
            if let Some(seen_before) = seen_text.seen_before(passage_key, text_entering.reader)? {
                reread.passage_bytes_seen[seen_before as usize] += line_bytes;
            }
            keys_to_note.extend([line_key, passage_key]);
        }
        for key in keys_to_note {
            seen_text.note(key, text_entering.reader, !text_entering.is_a_tool_result)?;
        }
        if text_entering.is_a_tool_result {
            write_reread(connection, session_id, &text_entering.tool_call_id, &reread)?;
        }
    }
    seen_text.keep()
}

fn load_seen_text<'database>(
    connection: &'database Connection,
    session_id: &str,
) -> Result<SeenText<'database>, String> {
    let session_number: i64 = connection
        .prepare_cached("SELECT MIN(reader_number) FROM reader WHERE session_id = ?1")
        .and_then(|mut statement| statement.query_row(params![session_id], |row| row.get(0)))
        .map_err(describe_failure)?;
    let was_compared_before: bool = connection
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM seen_text WHERE session_number = ?1)")
        .and_then(|mut statement| statement.query_row(params![session_number], |row| row.get(0)))
        .map_err(describe_failure)?;
    Ok(SeenText {
        connection,
        session_number,
        holds_the_whole_session: !was_compared_before,
        contexts: HashMap::new(),
        first_written_by_an_agent: HashMap::new(),
    })
}

fn forget_what_was_compared(connection: &Connection, session_id: &str) -> Result<(), String> {
    for forgetting in [
        "DELETE FROM seen_text WHERE session_number = (SELECT MIN(reader_number) FROM reader WHERE session_id = ?1)",
        "DELETE FROM compared_tool_call WHERE tool_call_id IN (SELECT tool_call_id FROM tool_call WHERE session_id = ?1)",
        "DELETE FROM result_reread WHERE session_id = ?1",
    ] {
        connection
            .execute(forgetting, params![session_id])
            .map_err(describe_failure)?;
    }
    Ok(())
}

fn number_of_a_reader(
    connection: &Connection,
    session_id: &str,
    agent_id: &str,
) -> Result<i64, String> {
    connection
        .prepare_cached("INSERT INTO reader (agent_id, session_id) VALUES (?1, ?2) ON CONFLICT(agent_id) DO NOTHING")
        .and_then(|mut statement| statement.execute(params![agent_id, session_id]))
        .map_err(describe_failure)?;
    connection
        .prepare_cached("SELECT reader_number FROM reader WHERE agent_id = ?1")
        .and_then(|mut statement| statement.query_row(params![agent_id], |row| row.get(0)))
        .map_err(describe_failure)
}

fn texts_not_compared_yet(
    connection: &Connection,
    session_id: &str,
    only_of: Option<&NewPieces>,
) -> Result<Vec<TextEntering>, String> {
    let which_pieces = if only_of.is_some() {
        "context_piece.agent_id = ?1 AND context_piece.context_piece_id > ?2"
    } else {
        "context_piece.session_id = ?1 AND context_piece.context_piece_id > ?2"
    };
    let (whose, after_context_piece_id) = only_of.map_or((session_id, 0), |pieces| {
        (pieces.agent_id.as_str(), pieces.after_context_piece_id)
    });
    let mut statement = connection
        .prepare_cached(&format!(
            "SELECT context_piece.tool_call_id, context_piece.agent_id, context_piece.context_number,
                    context_piece.kind, tool_call.tool_name, tool_call.called_ms, tool_call.returned_ms,
                    tool_call.call_record_id, tool_call.result_record_id
             FROM context_piece
             JOIN tool_call ON tool_call.tool_call_id = context_piece.tool_call_id
             WHERE {which_pieces} AND +context_piece.kind IN (?3, ?4)
               AND NOT EXISTS (SELECT 1 FROM compared_tool_call
                               WHERE compared_tool_call.tool_call_id = context_piece.tool_call_id
                                 AND compared_tool_call.is_a_tool_result = (context_piece.kind = ?3))"
        ))
        .map_err(describe_failure)?;
    let mut rows = statement
        .query(params![
            whose,
            after_context_piece_id,
            TOOL_RESULT_PIECE,
            TOOL_INPUT_PIECE
        ])
        .map_err(describe_failure)?;
    let mut reader_numbers: HashMap<String, i64> = HashMap::new();
    let mut texts_entering: Vec<TextEntering> = Vec::new();
    while let Some(row) = rows.next().map_err(describe_failure)? {
        let agent_id: String = row.get(1).map_err(describe_failure)?;
        let piece_kind: String = row.get(3).map_err(describe_failure)?;
        let tool_name: String = row.get(4).map_err(describe_failure)?;
        let is_a_tool_result = piece_kind == TOOL_RESULT_PIECE;
        if !is_a_tool_result && !TOOLS_WHOSE_INPUT_IS_FILE_TEXT.contains(&tool_name.as_str()) {
            continue;
        }
        let called_ms: i64 = row.get(5).map_err(describe_failure)?;
        let returned_ms: Option<i64> = row.get(6).map_err(describe_failure)?;
        let call_record_id: i64 = row.get(7).map_err(describe_failure)?;
        let result_record_id: Option<i64> = row.get(8).map_err(describe_failure)?;
        let (at_ms, record_id) = if is_a_tool_result {
            let (Some(returned_ms), Some(result_record_id)) = (returned_ms, result_record_id)
            else {
                continue;
            };
            (returned_ms, result_record_id)
        } else {
            (called_ms, call_record_id)
        };
        let reader_number = match reader_numbers.get(&agent_id) {
            Some(reader_number) => *reader_number,
            None => {
                let reader_number = number_of_a_reader(connection, session_id, &agent_id)?;
                reader_numbers.insert(agent_id, reader_number);
                reader_number
            }
        };
        texts_entering.push(TextEntering {
            at_ms,
            is_a_tool_result,
            tool_call_id: row.get(0).map_err(describe_failure)?,
            reader: Reader {
                reader_number,
                context_number: row.get(2).map_err(describe_failure)?,
            },
            record_id,
        });
    }
    Ok(texts_entering)
}

fn text_that_entered(line: &[u8], text_entering: &TextEntering) -> Option<String> {
    if text_entering.is_a_tool_result {
        text_of_a_tool_result(line, &text_entering.tool_call_id)
    } else {
        text_a_tool_call_wrote(line, &text_entering.tool_call_id)
    }
}

fn text_of_a_tool_result(line: &[u8], tool_call_id: &str) -> Option<String> {
    let record = serde_json::from_slice::<UserRecord>(line).ok()?;
    let content_blocks =
        serde_json::from_str::<Vec<ContentBlock>>(record.message?.content?.get()).ok()?;
    let result = content_blocks
        .into_iter()
        .find(|block| block.tool_use_id.as_deref() == Some(tool_call_id))?
        .content?
        .get();
    if result.starts_with('"') {
        return serde_json::from_str::<String>(result).ok();
    }
    let text_parts = serde_json::from_str::<Vec<TextPart>>(result).ok()?;
    Some(
        text_parts
            .into_iter()
            .filter_map(|text_part| text_part.text)
            .collect::<Vec<String>>()
            .join("\n"),
    )
}

pub fn input_of_a_tool_call<'line>(line: &'line [u8], tool_call_id: &str) -> Option<&'line str> {
    let record = serde_json::from_slice::<AssistantRecord>(line).ok()?;
    let content_blocks =
        serde_json::from_str::<Vec<ContentBlock>>(record.message?.content?.get()).ok()?;
    Some(
        content_blocks
            .into_iter()
            .find(|block| block.id.as_deref() == Some(tool_call_id))?
            .input?
            .get(),
    )
}

fn text_a_tool_call_wrote(line: &[u8], tool_call_id: &str) -> Option<String> {
    let input = input_of_a_tool_call(line, tool_call_id)?;
    let written = serde_json::from_str::<WrittenInput>(input).ok()?;
    let texts_written: Vec<String> = written
        .content
        .into_iter()
        .chain(written.new_string)
        .chain(
            written
                .edits
                .unwrap_or_default()
                .into_iter()
                .filter_map(|edit| edit.new_string),
        )
        .collect();
    Some(texts_written.join("\n"))
}

pub fn line_without_its_number(line: &str) -> &str {
    let line = line.trim();
    if let Some((file_name, after_the_file_name)) = line.split_once(':') {
        let names_a_file = !file_name.is_empty()
            && !file_name.contains(char::is_whitespace)
            && file_name.contains(['/', '.']);
        if names_a_file {
            if let Some(after_the_number) = after_a_line_number(after_the_file_name, &[':', '-']) {
                return after_the_number;
            }
        }
    }
    after_a_line_number(line, &['→', '\t', ':', '-']).unwrap_or(line)
}

fn after_a_line_number<'line>(
    line: &'line str,
    marks_after_the_number: &[char],
) -> Option<&'line str> {
    let after_the_digits = line.trim_start_matches(|character: char| character.is_ascii_digit());
    if after_the_digits.len() == line.len() {
        return None;
    }
    after_the_digits
        .strip_prefix(marks_after_the_number)
        .map(str::trim)
}

fn key_of_a_line(line: &str) -> i64 {
    first_eight_bytes(&blake3::hash(line.as_bytes()))
}

fn key_of_a_passage(line_key_before: i64, line_key: i64) -> i64 {
    let mut both_keys = [0; 16];
    both_keys[..8].copy_from_slice(&line_key_before.to_le_bytes());
    both_keys[8..].copy_from_slice(&line_key.to_le_bytes());
    first_eight_bytes(&blake3::keyed_hash(PASSAGE_HASH_KEY, &both_keys))
}

fn first_eight_bytes(digest: &blake3::Hash) -> i64 {
    let mut first_bytes = [0; 8];
    first_bytes.copy_from_slice(&digest.as_bytes()[..8]);
    i64::from_le_bytes(first_bytes)
}

fn write_reread(
    connection: &Connection,
    session_id: &str,
    tool_call_id: &str,
    reread: &ResultReread,
) -> Result<(), String> {
    let [line_still, line_earlier, line_read, line_wrote] =
        reread.line_bytes_seen.map(|bytes| bytes as i64);
    let [passage_still, passage_earlier, passage_read, passage_wrote] =
        reread.passage_bytes_seen.map(|bytes| bytes as i64);
    connection
        .prepare_cached(
            "INSERT INTO result_reread (tool_call_id, session_id, text_bytes,
             line_bytes_still_in_context, line_bytes_from_an_earlier_context,
             line_bytes_another_agent_read, line_bytes_another_agent_wrote,
             passage_bytes_still_in_context, passage_bytes_from_an_earlier_context,
             passage_bytes_another_agent_read, passage_bytes_another_agent_wrote)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) ON CONFLICT(tool_call_id) DO NOTHING",
        )
        .and_then(|mut statement| {
            statement.execute(params![
                tool_call_id,
                session_id,
                reread.text_bytes as i64,
                line_still,
                line_earlier,
                line_read,
                line_wrote,
                passage_still,
                passage_earlier,
                passage_read,
                passage_wrote
            ])
        })
        .map(|_| ())
        .map_err(describe_failure)
}

fn describe_failure(error: rusqlite::Error) -> String {
    format!("the database failed while measuring what was read again: {error}")
}
