use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::Path;

use serde_json::{json, Value};

pub const TURNS_BETWEEN_COMPACTIONS: usize = 30;
const FIRST_MS: i64 = 1_798_452_000_000;
const MS_BETWEEN_TURNS: i64 = 7_000;

pub fn append(path: &Path, lines: &[Value]) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
}

fn at(turn: usize, later_ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(FIRST_MS + turn as i64 * MS_BETWEEN_TURNS + later_ms)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub fn turns(name: &str, turns: std::ops::Range<usize>) -> Vec<Value> {
    turns.flat_map(|turn| lines_of_a_turn(name, turn)).collect()
}

fn lines_of_a_turn(name: &str, turn: usize) -> Vec<Value> {
    let turn_in_its_context = turn % TURNS_BETWEEN_COMPACTIONS;
    let mut lines = Vec::new();
    if turn > 0 && turn_in_its_context == 0 {
        lines.push(json!({
            "type": "system", "subtype": "compact_boundary", "uuid": format!("{name}-compaction-{turn}"),
            "timestamp": at(turn, 0), "compactMetadata": {"trigger": "auto", "preTokens": 9000, "postTokens": 900}
        }));
        lines.push(json!({
            "type": "user", "uuid": format!("{name}-summary-{turn}"), "timestamp": at(turn, 1),
            "isCompactSummary": true, "message": {"role": "user", "content": format!("so far {turn} turns went by")}
        }));
    }
    let tool_call_id = format!("{name}-call-{turn}");
    let (tool_name, input) = if turn % 5 == 4 {
        (
            "Write",
            json!({"file_path": "/work/a.rs", "content": text_read_at(turn)}),
        )
    } else {
        ("Read", json!({"file_path": "/work/a.rs"}))
    };
    lines.push(json!({
        "type": "assistant", "uuid": format!("{name}-answer-{turn}"), "timestamp": at(turn, 1000), "cwd": "/work",
        "message": {
            "id": format!("{name}-message-{turn}"), "model": "claude-opus-5-6", "role": "assistant",
            "content": [
                {"type": "text", "text": format!("turn {turn} looks at the file")},
                {"type": "tool_use", "id": tool_call_id, "name": tool_name, "input": input}
            ],
            "usage": {
                "input_tokens": 10, "output_tokens": 40 + turn % 7,
                "cache_creation_input_tokens": 150 + turn % 11,
                "cache_read_input_tokens": 1000 + turn_in_its_context * 210
            }
        }
    }));
    lines.push(json!({
        "type": "user", "uuid": format!("{name}-result-{turn}"), "timestamp": at(turn, 2000),
        "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": tool_call_id, "content": text_read_at(turn)}
        ]}
    }));
    lines
}

fn text_read_at(turn: usize) -> String {
    (0..12)
        .map(|line| format!("{line}\tlet value_{} = {};\n", line % 5, (turn + line) % 37))
        .collect()
}
