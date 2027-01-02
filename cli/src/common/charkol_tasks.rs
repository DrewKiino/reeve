use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::common::database::{
    CharkolLineKey, CharkolRunFileProgress, CharkolTaskChangeRow, CharkolTaskFinishRow,
    CharkolTaskTurnRow, Database,
};

const RUN_FILE_EXTENSION: &str = "log";
const ERRORS_FILE_BESIDE_THE_RUNS: &str = "errors.log";
const LINE_END: u8 = b'\n';
const FIELD_SEPARATOR: u8 = b' ';
const WORDS_BEFORE_THE_FIELDS: usize = 5;
const POSITION_OF_THE_LINE_NAME: usize = 4;
const READ_BUFFER_BYTES: usize = 1 << 20;
const NO_VALUE: &str = "none";
const TURN_LINE: &[u8] = b"agent_task_turn";
const FINISH_LINE: &[u8] = b"agent_task_finished";
const REVERT_LINE: &[u8] = b"agent_task_reverted";
const REAPPLY_LINE: &[u8] = b"agent_task_reapplied";
const REVERTED_CHANGE: &str = "reverted";
const REAPPLIED_CHANGE: &str = "reapplied";

#[derive(Default)]
pub struct CharkolRunFilesRead {
    pub run_files_with_new_lines: u64,
    pub lines_added: u64,
    pub task_rows_added: u64,
    pub task_lines_that_could_not_be_read: u64,
    pub run_files_gone_since_the_last_parse: Vec<String>,
}

struct RunFile {
    run: String,
    path: PathBuf,
}

enum TaskLine {
    OfAnotherKind,
    CouldNotBeRead,
    Recorded(u64),
}

type Fields<'line> = HashMap<&'line str, Option<String>>;

struct MissingOrMalformedField;

pub fn read_charkol_run_files(
    database: &Database,
    logs_folder: &Path,
) -> Result<CharkolRunFilesRead, String> {
    let run_files = run_files_in(logs_folder);
    let mut files_read = CharkolRunFilesRead::default();
    for run_file in &run_files {
        database.begin()?;
        match read_new_lines_of(database, run_file, &mut files_read) {
            Ok(()) => database.commit()?,
            Err(failure) => {
                database.roll_back();
                return Err(failure);
            }
        }
    }
    let runs_on_disk: BTreeSet<&str> = run_files
        .iter()
        .map(|run_file| run_file.run.as_str())
        .collect();
    for run in database.charkol_runs_read()? {
        if !runs_on_disk.contains(run.as_str()) {
            database.forget_charkol_run_file(&run)?;
            files_read.run_files_gone_since_the_last_parse.push(run);
        }
    }
    Ok(files_read)
}

fn run_files_in(logs_folder: &Path) -> Vec<RunFile> {
    let Ok(entries) = fs::read_dir(logs_folder) else {
        return Vec::new();
    };
    let mut run_files: Vec<RunFile> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().and_then(|extension| extension.to_str()) == Some(RUN_FILE_EXTENSION)
                && path.file_name().and_then(|name| name.to_str())
                    != Some(ERRORS_FILE_BESIDE_THE_RUNS)
                && path.is_file()
        })
        .filter_map(|path| {
            let run = path.file_stem()?.to_str()?.to_owned();
            Some(RunFile { run, path })
        })
        .collect();
    run_files.sort_by(|first, second| first.run.cmp(&second.run));
    run_files
}

fn read_new_lines_of(
    database: &Database,
    run_file: &RunFile,
    files_read: &mut CharkolRunFilesRead,
) -> Result<(), String> {
    let Ok(file) = File::open(&run_file.path) else {
        return Ok(());
    };
    let file_length = file
        .metadata()
        .map_err(|error| format!("{} cannot be measured: {error}", run_file.path.display()))?
        .len();
    let mut progress = database.charkol_run_file_progress(&run_file.run)?;
    if file_length < progress.bytes_read {
        progress = CharkolRunFileProgress {
            bytes_read: 0,
            lines_read: 0,
        };
    }
    if file_length == progress.bytes_read {
        return Ok(());
    }
    let mut reader = BufReader::with_capacity(READ_BUFFER_BYTES, file);
    reader
        .seek(SeekFrom::Start(progress.bytes_read))
        .map_err(|error| {
            format!(
                "{} cannot be read from where the last parse stopped: {error}",
                run_file.path.display()
            )
        })?;
    let lines_read_before = progress.lines_read;
    let mut line = Vec::new();
    loop {
        line.clear();
        let bytes_in_the_line = reader
            .read_until(LINE_END, &mut line)
            .map_err(|error| format!("{} cannot be read: {error}", run_file.path.display()))?;
        if bytes_in_the_line == 0 || line.last() != Some(&LINE_END) {
            break;
        }
        progress.bytes_read += bytes_in_the_line as u64;
        progress.lines_read += 1;
        let key = CharkolLineKey {
            run: &run_file.run,
            line_number: progress.lines_read,
        };
        match record_task_line(database, &key, &line[..line.len() - 1])? {
            TaskLine::OfAnotherKind => {}
            TaskLine::CouldNotBeRead => files_read.task_lines_that_could_not_be_read += 1,
            TaskLine::Recorded(rows_added) => files_read.task_rows_added += rows_added,
        }
    }
    let lines_added = progress.lines_read - lines_read_before;
    if lines_added > 0 {
        files_read.run_files_with_new_lines += 1;
        files_read.lines_added += lines_added;
    }
    database.advance_charkol_run_file(&run_file.run, &progress)
}

fn record_task_line(
    database: &Database,
    key: &CharkolLineKey,
    line: &[u8],
) -> Result<TaskLine, String> {
    let mut words = line.splitn(WORDS_BEFORE_THE_FIELDS + 1, |byte| *byte == FIELD_SEPARATOR);
    let Some(name) = words.nth(POSITION_OF_THE_LINE_NAME) else {
        return Ok(TaskLine::OfAnotherKind);
    };
    if ![TURN_LINE, FINISH_LINE, REVERT_LINE, REAPPLY_LINE].contains(&name) {
        return Ok(TaskLine::OfAnotherKind);
    }
    let Ok(field_text) = std::str::from_utf8(words.next().unwrap_or_default()) else {
        return Ok(TaskLine::CouldNotBeRead);
    };
    let Some(fields) = fields_of(field_text) else {
        return Ok(TaskLine::CouldNotBeRead);
    };
    let rows_added = match name {
        TURN_LINE => record_turn(database, key, &fields),
        FINISH_LINE => record_finish(database, key, &fields),
        REVERT_LINE => record_change(database, key, &fields, REVERTED_CHANGE),
        _ => record_change(database, key, &fields, REAPPLIED_CHANGE),
    };
    match rows_added {
        Ok(rows_added) => rows_added.map(TaskLine::Recorded),
        Err(MissingOrMalformedField) => Ok(TaskLine::CouldNotBeRead),
    }
}

fn record_turn(
    database: &Database,
    key: &CharkolLineKey,
    fields: &Fields,
) -> Result<Result<u64, String>, MissingOrMalformedField> {
    let turn = CharkolTaskTurnRow {
        task_id: required(integer(fields, "task")?)?,
        agent: text(fields, "agent"),
        provider: text(fields, "provider"),
        side: text(fields, "side"),
        claude_session: text(fields, "claude_session"),
        sent_ms: integer(fields, "sent_ms")?,
        ended_ms: integer(fields, "ended_ms")?,
        reached: required(truth(fields, "reached")?)?,
        compactions: integer(fields, "compactions")?,
    };
    Ok(database.insert_charkol_task_turn(key, &turn))
}

fn record_finish(
    database: &Database,
    key: &CharkolLineKey,
    fields: &Fields,
) -> Result<Result<u64, String>, MissingOrMalformedField> {
    let finish = CharkolTaskFinishRow {
        task_id: required(integer(fields, "task")?)?,
        agent: text(fields, "agent"),
        agent_id: text(fields, "agent_id"),
        status: required(text(fields, "status"))?,
        failed_because: text(fields, "failed_because"),
        at_ms: required(integer(fields, "at_ms")?)?,
    };
    Ok(database.insert_charkol_task_finish(key, &finish))
}

fn record_change(
    database: &Database,
    key: &CharkolLineKey,
    fields: &Fields,
    kind: &str,
) -> Result<Result<u64, String>, MissingOrMalformedField> {
    let change = CharkolTaskChangeRow {
        task_id: required(integer(fields, "task")?)?,
        kind,
        at_ms: required(integer(fields, "at_ms")?)?,
    };
    Ok(database.insert_charkol_task_change(key, &change))
}

fn required<T>(value: Option<T>) -> Result<T, MissingOrMalformedField> {
    value.ok_or(MissingOrMalformedField)
}

fn text<'fields>(fields: &'fields Fields, key: &str) -> Option<&'fields str> {
    fields.get(key).and_then(Option::as_deref)
}

fn integer(fields: &Fields, key: &str) -> Result<Option<i64>, MissingOrMalformedField> {
    text(fields, key)
        .map(|value| value.parse().map_err(|_| MissingOrMalformedField))
        .transpose()
}

fn truth(fields: &Fields, key: &str) -> Result<Option<bool>, MissingOrMalformedField> {
    text(fields, key)
        .map(|value| value.parse().map_err(|_| MissingOrMalformedField))
        .transpose()
}

fn fields_of(field_text: &str) -> Option<Fields<'_>> {
    let mut fields = HashMap::new();
    let mut rest = field_text;
    loop {
        rest = rest.trim_start_matches(' ');
        if rest.is_empty() {
            return Some(fields);
        }
        let (key, after_the_key) = rest.split_once('=')?;
        if key.is_empty() || key.contains(' ') {
            return None;
        }
        let (value, after_the_value) = match after_the_key.strip_prefix('"') {
            Some(quoted) => {
                let (value, after_the_value) = unquoted(quoted)?;
                (Some(value), after_the_value)
            }
            None => {
                let word_end = after_the_key.find(' ').unwrap_or(after_the_key.len());
                let word = &after_the_key[..word_end];
                (
                    (word != NO_VALUE).then(|| word.to_owned()),
                    &after_the_key[word_end..],
                )
            }
        };
        fields.insert(key, value);
        rest = after_the_value;
    }
}

fn unquoted(after_the_opening_quote: &str) -> Option<(String, &str)> {
    let mut value = String::new();
    let mut characters = after_the_opening_quote.char_indices();
    while let Some((position, character)) = characters.next() {
        match character {
            '"' => return Some((value, &after_the_opening_quote[position + 1..])),
            '\\' => {
                let (_, escaped) = characters.next()?;
                match escaped {
                    'n' => value.push('\n'),
                    't' => value.push('\t'),
                    'r' => value.push('\r'),
                    '0' => value.push('\0'),
                    '\\' | '"' | '\'' => value.push(escaped),
                    'u' => {
                        let (_, opening_brace) = characters.next()?;
                        if opening_brace != '{' {
                            return None;
                        }
                        let mut hex_digits = String::new();
                        loop {
                            let (_, digit) = characters.next()?;
                            if digit == '}' {
                                break;
                            }
                            hex_digits.push(digit);
                        }
                        value.push(char::from_u32(u32::from_str_radix(&hex_digits, 16).ok()?)?);
                    }
                    _ => return None,
                }
            }
            _ => value.push(character),
        }
    }
    None
}
