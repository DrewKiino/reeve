use std::collections::HashMap;
use std::fs::File;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, BufReader, Seek, SeekFrom};

use rusqlite::{params, Connection};

use crate::common::store::Store;
use crate::common::transcript_records::{
    AssistantRecord, ContentBlock, TextPart, UserRecord, WrittenInput,
};

const LINE_END: u8 = b'\n';
const TRANSCRIPT_LINE_BUFFER_BYTES: usize = 1 << 16;
const TOOL_RESULT_PIECE: &str = "tool result";
const TOOL_INPUT_PIECE: &str = "tool input";
const TOOLS_WHOSE_INPUT_IS_FILE_TEXT: [&str; 3] = ["Edit", "Write", "MultiEdit"];
const KEY_BEFORE_THE_FIRST_LINE: u64 = 0;
const PLACES_SEEN: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Reader {
    agent_number: u32,
    context_number: u32,
}

#[derive(Clone, Copy)]
enum SeenBefore {
    StillInContext = 0,
    InAnEarlierContext = 1,
    ReadByAnotherAgent = 2,
    WrittenByAnotherAgent = 3,
}

struct Sightings {
    was_first_written_by_an_agent: bool,
    readers: Vec<Reader>,
}

struct TextEntering {
    at_ms: i64,
    is_a_tool_result: bool,
    tool_call_id: String,
    reader: Reader,
    transcript_path: String,
    line_byte_offset: u64,
}

#[derive(Default)]
struct SeenText {
    sightings_by_key: HashMap<u64, Sightings>,
}

impl SeenText {
    fn seen_before(&self, key: u64, reader: Reader) -> Option<SeenBefore> {
        let sightings = self.sightings_by_key.get(&key)?;
        match sightings
            .readers
            .iter()
            .find(|earlier| earlier.agent_number == reader.agent_number)
        {
            Some(earlier) if earlier.context_number == reader.context_number => {
                Some(SeenBefore::StillInContext)
            }
            Some(_) => Some(SeenBefore::InAnEarlierContext),
            None if sightings.was_first_written_by_an_agent => {
                Some(SeenBefore::WrittenByAnotherAgent)
            }
            None => Some(SeenBefore::ReadByAnotherAgent),
        }
    }

    fn note(&mut self, key: u64, reader: Reader, was_written_by_the_agent: bool) {
        let sightings = self.sightings_by_key.entry(key).or_insert(Sightings {
            was_first_written_by_an_agent: was_written_by_the_agent,
            readers: Vec::new(),
        });
        match sightings
            .readers
            .iter_mut()
            .find(|earlier| earlier.agent_number == reader.agent_number)
        {
            Some(earlier) => earlier.context_number = reader.context_number,
            None => sightings.readers.push(reader),
        }
    }
}

#[derive(Default)]
struct ResultReread {
    text_bytes: u64,
    line_bytes_seen: [u64; PLACES_SEEN],
    passage_bytes_seen: [u64; PLACES_SEEN],
}

#[derive(Default)]
struct TranscriptLines {
    open_files: HashMap<String, File>,
}

impl TranscriptLines {
    fn line_at(&mut self, transcript_path: &str, line_byte_offset: u64) -> Option<Vec<u8>> {
        if !self.open_files.contains_key(transcript_path) {
            self.open_files.insert(
                transcript_path.to_owned(),
                File::open(transcript_path).ok()?,
            );
        }
        let file = self.open_files.get_mut(transcript_path)?;
        transcript_line_at(file, line_byte_offset)
    }
}

pub fn transcript_line_at(file: &mut File, line_byte_offset: u64) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(line_byte_offset)).ok()?;
    let mut line = Vec::new();
    BufReader::with_capacity(TRANSCRIPT_LINE_BUFFER_BYTES, file)
        .read_until(LINE_END, &mut line)
        .ok()?;
    Some(line)
}

pub fn measure_rereading(store: &Store, session_id: &str) -> Result<(), String> {
    let connection = store.connection();
    let texts_entering = texts_entering_in_order(connection, session_id)?;
    let mut transcript_lines = TranscriptLines::default();
    let mut lines_seen = SeenText::default();
    let mut passages_seen = SeenText::default();
    let mut rereads: Vec<(String, ResultReread)> = Vec::new();
    for text_entering in texts_entering {
        let Some(text) = transcript_lines
            .line_at(
                &text_entering.transcript_path,
                text_entering.line_byte_offset,
            )
            .and_then(|line| text_that_entered(&line, &text_entering))
        else {
            continue;
        };
        let mut reread = ResultReread::default();
        let mut keys_to_note: Vec<(u64, u64)> = Vec::new();
        let mut line_key_before = KEY_BEFORE_THE_FIRST_LINE;
        for line in text.lines().map(line_without_its_number) {
            if line.is_empty() {
                continue;
            }
            let line_key = key_of(&line);
            let passage_key = key_of(&(line_key_before, line_key));
            line_key_before = line_key;
            let line_bytes = line.len() as u64;
            reread.text_bytes += line_bytes;
            if let Some(seen_before) = lines_seen.seen_before(line_key, text_entering.reader) {
                reread.line_bytes_seen[seen_before as usize] += line_bytes;
            }
            if let Some(seen_before) = passages_seen.seen_before(passage_key, text_entering.reader)
            {
                reread.passage_bytes_seen[seen_before as usize] += line_bytes;
            }
            keys_to_note.push((line_key, passage_key));
        }
        let was_written_by_the_agent = !text_entering.is_a_tool_result;
        for (line_key, passage_key) in keys_to_note {
            lines_seen.note(line_key, text_entering.reader, was_written_by_the_agent);
            passages_seen.note(passage_key, text_entering.reader, was_written_by_the_agent);
        }
        if text_entering.is_a_tool_result {
            rereads.push((text_entering.tool_call_id, reread));
        }
    }
    store.begin()?;
    match write_rereads(connection, session_id, &rereads) {
        Ok(()) => store.commit(),
        Err(store_failure) => {
            store.roll_back();
            Err(store_failure)
        }
    }
}

fn texts_entering_in_order(
    connection: &Connection,
    session_id: &str,
) -> Result<Vec<TextEntering>, String> {
    let mut statement = connection
        .prepare_cached(
            "SELECT context_piece.tool_call_id, context_piece.agent_id, context_piece.context_number,
                    context_piece.kind, tool_call.tool_name, tool_call.called_ms, tool_call.returned_ms,
                    tool_call.call_byte_offset, tool_call.result_byte_offset, transcript_file.path
             FROM context_piece
             JOIN tool_call ON tool_call.tool_call_id = context_piece.tool_call_id
             JOIN transcript_file ON transcript_file.transcript_file_id = tool_call.transcript_file_id
             WHERE context_piece.session_id = ?1 AND context_piece.kind IN (?2, ?3)",
        )
        .map_err(describe_failure)?;
    let mut rows = statement
        .query(params![session_id, TOOL_RESULT_PIECE, TOOL_INPUT_PIECE])
        .map_err(describe_failure)?;
    let mut agent_numbers: HashMap<String, u32> = HashMap::new();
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
        let call_byte_offset: i64 = row.get(7).map_err(describe_failure)?;
        let result_byte_offset: Option<i64> = row.get(8).map_err(describe_failure)?;
        let (at_ms, line_byte_offset) = if is_a_tool_result {
            let (Some(returned_ms), Some(result_byte_offset)) = (returned_ms, result_byte_offset)
            else {
                continue;
            };
            (returned_ms, result_byte_offset)
        } else {
            (called_ms, call_byte_offset)
        };
        let next_agent_number = agent_numbers.len() as u32;
        let agent_number = *agent_numbers.entry(agent_id).or_insert(next_agent_number);
        let context_number: i64 = row.get(2).map_err(describe_failure)?;
        texts_entering.push(TextEntering {
            at_ms,
            is_a_tool_result,
            tool_call_id: row.get(0).map_err(describe_failure)?,
            reader: Reader {
                agent_number,
                context_number: context_number.unsigned_abs() as u32,
            },
            transcript_path: row.get(9).map_err(describe_failure)?,
            line_byte_offset: line_byte_offset.unsigned_abs(),
        });
    }
    texts_entering.sort_by(|first, second| {
        (first.at_ms, first.is_a_tool_result, &first.tool_call_id).cmp(&(
            second.at_ms,
            second.is_a_tool_result,
            &second.tool_call_id,
        ))
    });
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

fn key_of(hashed: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    hashed.hash(&mut hasher);
    hasher.finish()
}

fn write_rereads(
    connection: &Connection,
    session_id: &str,
    rereads: &[(String, ResultReread)],
) -> Result<(), String> {
    connection
        .execute(
            "DELETE FROM result_reread WHERE session_id = ?1",
            params![session_id],
        )
        .map_err(describe_failure)?;
    let mut insert_reread = connection
        .prepare_cached(
            "INSERT INTO result_reread (tool_call_id, session_id, text_bytes,
             line_bytes_still_in_context, line_bytes_from_an_earlier_context,
             line_bytes_another_agent_read, line_bytes_another_agent_wrote,
             passage_bytes_still_in_context, passage_bytes_from_an_earlier_context,
             passage_bytes_another_agent_read, passage_bytes_another_agent_wrote)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) ON CONFLICT(tool_call_id) DO NOTHING",
        )
        .map_err(describe_failure)?;
    for (tool_call_id, reread) in rereads {
        insert_reread
            .execute(params![
                tool_call_id,
                session_id,
                reread.text_bytes as i64,
                reread.line_bytes_seen[SeenBefore::StillInContext as usize] as i64,
                reread.line_bytes_seen[SeenBefore::InAnEarlierContext as usize] as i64,
                reread.line_bytes_seen[SeenBefore::ReadByAnotherAgent as usize] as i64,
                reread.line_bytes_seen[SeenBefore::WrittenByAnotherAgent as usize] as i64,
                reread.passage_bytes_seen[SeenBefore::StillInContext as usize] as i64,
                reread.passage_bytes_seen[SeenBefore::InAnEarlierContext as usize] as i64,
                reread.passage_bytes_seen[SeenBefore::ReadByAnotherAgent as usize] as i64,
                reread.passage_bytes_seen[SeenBefore::WrittenByAnotherAgent as usize] as i64,
            ])
            .map_err(describe_failure)?;
    }
    Ok(())
}

fn describe_failure(error: rusqlite::Error) -> String {
    format!("the store failed while measuring what was read again: {error}")
}
