use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

const LINE_END: u8 = b'\n';
const LONGEST_SUMMARY_CHARACTERS: usize = 140;
const INPUT_FIELDS_THAT_SAY_WHAT_A_CALL_DID: [&str; 10] = [
    "file_path",
    "command",
    "pattern",
    "query",
    "url",
    "description",
    "skill",
    "path",
    "prompt",
    "message",
];

pub fn what_a_tool_call_did(
    transcript_path: &Path,
    line_byte_offset: u64,
    tool_call_id: &str,
) -> Option<String> {
    let mut reader = BufReader::new(File::open(transcript_path).ok()?);
    reader.seek(SeekFrom::Start(line_byte_offset)).ok()?;
    let mut line = Vec::new();
    reader.read_until(LINE_END, &mut line).ok()?;
    let record: Value = serde_json::from_slice(&line).ok()?;
    let input = record
        .get("message")?
        .get("content")?
        .as_array()?
        .iter()
        .find(|block| block.get("id").and_then(Value::as_str) == Some(tool_call_id))?
        .get("input")?
        .as_object()?;
    let telling_text = INPUT_FIELDS_THAT_SAY_WHAT_A_CALL_DID
        .iter()
        .find_map(|field| input.get(*field).and_then(Value::as_str))
        .or_else(|| input.values().find_map(Value::as_str))?;
    Some(on_one_short_line(telling_text))
}

fn on_one_short_line(text: &str) -> String {
    let on_one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if on_one_line.chars().count() <= LONGEST_SUMMARY_CHARACTERS {
        return on_one_line;
    }
    let mut shortened: String = on_one_line
        .chars()
        .take(LONGEST_SUMMARY_CHARACTERS)
        .collect();
    shortened.push_str("...");
    shortened
}
