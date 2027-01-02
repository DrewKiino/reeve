use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

mod sessions;
use sessions::{append, turns};

const MAIN_SESSION: &str = "33333333-3333-4333-8333-333333333333";

const DERIVED_TABLE_QUERIES: [&str; 7] = [
    "SELECT kind, tool_call_id, entered_with_message_id, context_number, round(entered_tokens, 6) AS entered,
            round(output_tokens, 6) AS output, round(carried_tokens, 6) AS carried, requests_carried,
            (SELECT group_concat(round(input_tokens + cache_write_5m_tokens + cache_read_tokens, 6))
             FROM context_piece_spend WHERE context_piece_spend.context_piece_id = context_piece.context_piece_id) AS spend
     FROM context_piece ORDER BY agent_id, context_number, context_piece_id",
    "SELECT agent_id, requests, contexts, shrinks_without_a_compaction, growths_with_nothing_recorded,
            round(prompt_tokens, 3) AS prompt, round(attributed_prompt_tokens, 3) AS attributed_prompt,
            round(output_tokens, 3) AS output, round(attributed_output_tokens, 3) AS attributed_output
     FROM attribution_check ORDER BY agent_id",
    "SELECT * FROM result_reread ORDER BY tool_call_id",
    "SELECT tool_call_id, result_read_by_message_id FROM tool_call ORDER BY tool_call_id",
    "SELECT * FROM agent_run ORDER BY agent_id",
    "SELECT COUNT(*) AS spends FROM context_piece_spend",
    "SELECT (SELECT COUNT(*) FROM pending_agent_run) + (SELECT COUNT(*) FROM pending_attribution)
            + (SELECT COUNT(*) FROM pending_launch_link) AS left_to_do",
];

struct Home {
    folder: PathBuf,
}

impl Home {
    fn new(test_name: &str) -> Home {
        let folder =
            std::env::temp_dir().join(format!("reeve-bits-{test_name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        for project in [".claude/projects/work", ".claude-2/projects/work"] {
            fs::create_dir_all(folder.join(project)).unwrap();
        }
        Home { folder }
    }

    fn transcript(&self, claude_folder: &str) -> PathBuf {
        self.folder
            .join(claude_folder)
            .join("projects/work")
            .join(format!("{MAIN_SESSION}.jsonl"))
    }

    fn subagent_transcript(&self) -> PathBuf {
        let subagents = self
            .transcript(".claude")
            .with_extension("")
            .join("subagents");
        fs::create_dir_all(&subagents).unwrap();
        subagents.join("agent-helper.jsonl")
    }

    fn reeve(&self, arguments: &[&str]) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_reeve"))
            .env("HOME", &self.folder)
            .env("USERPROFILE", &self.folder)
            .env("LOCALAPPDATA", &self.folder)
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn derived_rows(&self) -> Vec<Value> {
        DERIVED_TABLE_QUERIES
            .iter()
            .map(|question| {
                serde_json::from_str(&self.reeve(&["query", "--json", question])).unwrap()
            })
            .collect()
    }

    fn watch_the_second_folder(&self) {
        let second = self.folder.join(".claude-2");
        self.reeve(&["farm", "add", second.to_str().unwrap(), "--name", "second"]);
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn assert_same(at_once: &Home, bit_by_bit: &Home) {
    for ((question, expected), found) in DERIVED_TABLE_QUERIES
        .iter()
        .zip(at_once.derived_rows())
        .zip(bit_by_bit.derived_rows())
    {
        assert_eq!(expected, found, "{question}");
    }
}

fn copy_the_first_lines(from: &Path, to: &Path, line_count: usize) {
    let whole = fs::read_to_string(from).unwrap();
    let first_lines: String = whole.split_inclusive('\n').take(line_count).collect();
    fs::write(to, first_lines).unwrap();
}

#[test]
fn incremental_ingest_matches_full_ingest() {
    let at_once = Home::new("at-once");
    append(&at_once.transcript(".claude"), &turns("main", 0..130));
    append(&at_once.subagent_transcript(), &turns("helper", 130..200));
    at_once.reeve(&["parse"]);

    let bit_by_bit = Home::new("bit-by-bit");
    for (transcript, name, first_turn, last_turn) in [
        (bit_by_bit.transcript(".claude"), "main", 0, 130),
        (bit_by_bit.subagent_transcript(), "helper", 130, 200),
    ] {
        for line_group in turns(name, first_turn..last_turn).chunks(13) {
            append(&transcript, line_group);
            bit_by_bit.reeve(&["parse"]);
        }
    }
    assert_same(&at_once, &bit_by_bit);
}

#[test]
fn a_line_that_turns_up_late_is_counted_as_if_it_had_been_on_time() {
    let whole = turns("main", 0..100);
    let whole_session = Home::new("on-time");
    append(&whole_session.transcript(".claude"), &whole);
    whole_session.reeve(&["parse"]);

    let late = Home::new("late");
    let transcript = late.transcript(".claude");
    append(&transcript, &whole);
    let with_every_line = late.transcript(".claude-2");
    fs::rename(&transcript, &with_every_line).unwrap();
    let blanked: String = fs::read_to_string(&with_every_line)
        .unwrap()
        .split_inclusive('\n')
        .enumerate()
        .map(|(line_number, line)| {
            if (40..50).contains(&line_number) {
                format!(
                    "{{\"type\":\"mode\"{}}}\n",
                    " ".repeat(line.len() - "{\"type\":\"mode\"}\n".len())
                )
            } else {
                line.to_owned()
            }
        })
        .collect();
    fs::write(&transcript, blanked).unwrap();
    late.reeve(&["parse"]);
    late.watch_the_second_folder();
    late.reeve(&["parse"]);
    let folders_differ = "agent_run";
    for ((question, expected), found) in DERIVED_TABLE_QUERIES
        .iter()
        .zip(whole_session.derived_rows())
        .zip(late.derived_rows())
        .filter(|((question, _), _)| !question.contains(folders_differ))
    {
        assert_eq!(expected, found, "{question}");
    }
}

#[test]
fn stale_copy_does_not_change_derived_tables() {
    let home = Home::new("lagging");
    append(&home.transcript(".claude"), &turns("main", 0..90));
    home.reeve(&["parse"]);
    let before = home.reeve(&["query", "--json", "SELECT * FROM attribution_checkpoint"]);
    copy_the_first_lines(
        &home.transcript(".claude"),
        &home.transcript(".claude-2"),
        50,
    );
    home.watch_the_second_folder();
    home.reeve(&["parse"]);
    assert_eq!(
        before,
        home.reeve(&["query", "--json", "SELECT * FROM attribution_checkpoint"])
    );
}
