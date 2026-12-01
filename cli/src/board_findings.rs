use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::board_citations::{citations_in, Citation};
use crate::rereading::line_without_its_number;
use crate::transcript_files::{transcript_files_under, TranscriptFile};

const LINE_END: u8 = b'\n';
const TOOL_THAT_HANDS_BACK_A_FINAL_REPORT: &str = "SubagentHandback";
const LONGEST_FINDING_CHARACTERS: usize = 1200;
const SHORTEST_LINE_WORTH_MATCHING_CHARACTERS: usize = 8;
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
const CODE_FENCE: &str = "```";
const LIST_MARKERS: [&str; 3] = ["- ", "* ", "+ "];

#[derive(Serialize, Deserialize, Default)]
pub struct Board {
    pub agents: Vec<AgentThatReported>,
    pub findings: Vec<Finding>,
}

#[derive(Serialize, Deserialize)]
pub struct AgentThatReported {
    pub description: String,
    pub agent_type: String,
    pub finished_at: String,
    pub keys_of_lines_read: BTreeSet<u64>,
}

#[derive(Serialize, Deserialize)]
pub struct Finding {
    pub finding_id: usize,
    pub agent_index: usize,
    pub under_heading: Option<String>,
    pub text: String,
    pub citations: Vec<Citation>,
}

pub struct BoardFill {
    pub board: Board,
    pub subagents_in_the_session: usize,
    pub subagents_that_finished_in_time: usize,
    pub report_items_without_a_citation: usize,
}

struct ReportItem {
    under_heading: Option<String>,
    text: String,
}

struct SubagentRun {
    finished_at: String,
    final_report: Option<String>,
    keys_of_lines_read: BTreeSet<u64>,
}

impl Board {
    pub fn read_from(board_path: &Path) -> Result<Board, String> {
        let board_bytes = fs::read(board_path)
            .map_err(|error| format!("{} cannot be read: {error}", board_path.display()))?;
        serde_json::from_slice(&board_bytes)
            .map_err(|error| format!("{} is not a board: {error}", board_path.display()))
    }

    pub fn write_to(&self, board_path: &Path) -> Result<(), String> {
        let board_bytes = serde_json::to_vec(self)
            .map_err(|error| format!("the board cannot be written: {error}"))?;
        fs::write(board_path, board_bytes)
            .map_err(|error| format!("{} cannot be written: {error}", board_path.display()))
    }

    pub fn citation_count(&self) -> usize {
        self.findings
            .iter()
            .map(|finding| finding.citations.len())
            .sum()
    }
}

pub fn key_of_a_code_line(line: &str) -> Option<u64> {
    let line = line_without_its_number(line).trim();
    if line.chars().count() < SHORTEST_LINE_WORTH_MATCHING_CHARACTERS {
        return None;
    }
    Some(line.bytes().fold(FNV_OFFSET_BASIS, |key, byte| {
        (key ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
    }))
}

pub fn fill_board_from_final_reports(
    session_transcript: &Path,
    finished_before: &str,
) -> Result<BoardFill, String> {
    let subagent_transcripts: Vec<TranscriptFile> =
        transcript_files_under(&[PathBuf::from(session_transcript)])?
            .into_iter()
            .filter(|transcript_file| !transcript_file.is_main_thread)
            .collect();
    let subagents_in_the_session = subagent_transcripts.len();
    let mut runs_that_finished_in_time: Vec<(TranscriptFile, SubagentRun)> = Vec::new();
    for transcript_file in subagent_transcripts {
        let subagent_run = read_subagent_run(&transcript_file.path)?;
        if !subagent_run.finished_at.is_empty()
            && subagent_run.finished_at.as_str() < finished_before
        {
            runs_that_finished_in_time.push((transcript_file, subagent_run));
        }
    }
    runs_that_finished_in_time
        .sort_by(|(_, earlier), (_, later)| earlier.finished_at.cmp(&later.finished_at));

    let mut board_fill = BoardFill {
        board: Board::default(),
        subagents_in_the_session,
        subagents_that_finished_in_time: runs_that_finished_in_time.len(),
        report_items_without_a_citation: 0,
    };
    for (transcript_file, subagent_run) in runs_that_finished_in_time {
        let Some(final_report) = subagent_run.final_report else {
            continue;
        };
        let subagent_meta = transcript_file.subagent_meta();
        let agent_index = board_fill.board.agents.len();
        board_fill.board.agents.push(AgentThatReported {
            description: subagent_meta.description.unwrap_or_default(),
            agent_type: subagent_meta.agent_type.unwrap_or_default(),
            finished_at: subagent_run.finished_at,
            keys_of_lines_read: subagent_run.keys_of_lines_read,
        });
        let paths_the_report_writes = paths_written_in(&final_report);
        for report_item in items_of_a_report(&final_report) {
            let citations: Vec<Citation> = citations_in(&report_item.text)
                .into_iter()
                .map(|citation| with_its_longest_written_path(citation, &paths_the_report_writes))
                .collect();
            if citations.is_empty() {
                board_fill.report_items_without_a_citation += 1;
                continue;
            }
            let finding_id = board_fill.board.findings.len() + 1;
            board_fill.board.findings.push(Finding {
                finding_id,
                agent_index,
                under_heading: report_item.under_heading,
                text: shortened_to(&report_item.text, LONGEST_FINDING_CHARACTERS),
                citations,
            });
        }
    }
    Ok(board_fill)
}

fn read_subagent_run(transcript_path: &Path) -> Result<SubagentRun, String> {
    let transcript = File::open(transcript_path)
        .map_err(|error| format!("{} cannot be read: {error}", transcript_path.display()))?;
    let mut subagent_run = SubagentRun {
        finished_at: String::new(),
        final_report: None,
        keys_of_lines_read: BTreeSet::new(),
    };
    for line in BufReader::new(transcript).split(LINE_END) {
        let line =
            line.map_err(|error| format!("{} cannot be read: {error}", transcript_path.display()))?;
        let Ok(record) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        if let Some(timestamp) = record.get("timestamp").and_then(Value::as_str) {
            subagent_run.finished_at = timestamp.to_owned();
        }
        let Some(content_blocks) = record
            .get("message")
            .and_then(|message| message.get("content"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for content_block in content_blocks {
            match content_block.get("type").and_then(Value::as_str) {
                Some("tool_use") => {
                    if let Some(final_report) = final_report_handed_back(content_block) {
                        subagent_run.final_report = Some(final_report);
                    }
                }
                Some("tool_result") => {
                    for result_text in texts_of_a_tool_result(content_block) {
                        subagent_run
                            .keys_of_lines_read
                            .extend(result_text.lines().filter_map(key_of_a_code_line));
                    }
                }
                _ => {}
            }
        }
    }
    Ok(subagent_run)
}

fn final_report_handed_back(tool_call: &Value) -> Option<String> {
    if tool_call.get("name").and_then(Value::as_str) != Some(TOOL_THAT_HANDS_BACK_A_FINAL_REPORT) {
        return None;
    }
    tool_call
        .get("input")?
        .get("message")?
        .as_str()
        .map(str::to_owned)
}

fn texts_of_a_tool_result(tool_result: &Value) -> Vec<&str> {
    match tool_result.get("content") {
        Some(Value::String(result_text)) => vec![result_text.as_str()],
        Some(Value::Array(result_parts)) => result_parts
            .iter()
            .filter_map(|result_part| result_part.get("text").and_then(Value::as_str))
            .collect(),
        _ => Vec::new(),
    }
}

fn items_of_a_report(final_report: &str) -> Vec<ReportItem> {
    if let Some(report_rows) = rows_of_a_report_written_as_json(final_report) {
        return report_rows;
    }
    let mut report_items: Vec<ReportItem> = Vec::new();
    let mut under_heading: Option<String> = None;
    let mut item_text = String::new();
    let mut inside_a_code_fence = false;
    for line in final_report.lines() {
        let trimmed_line = line.trim();
        if trimmed_line.starts_with(CODE_FENCE) {
            inside_a_code_fence = !inside_a_code_fence;
            continue;
        }
        if inside_a_code_fence {
            add_line(&mut item_text, trimmed_line);
            continue;
        }
        if trimmed_line.is_empty() {
            close_item(&mut report_items, &under_heading, &mut item_text);
            continue;
        }
        if let Some(heading) = heading_on(trimmed_line) {
            close_item(&mut report_items, &under_heading, &mut item_text);
            report_items.push(ReportItem {
                under_heading: None,
                text: trimmed_line.to_owned(),
            });
            under_heading = Some(heading);
            continue;
        }
        if starts_a_list_item_or_table_row(trimmed_line) {
            close_item(&mut report_items, &under_heading, &mut item_text);
        }
        add_line(&mut item_text, trimmed_line);
    }
    close_item(&mut report_items, &under_heading, &mut item_text);
    report_items
}

fn rows_of_a_report_written_as_json(final_report: &str) -> Option<Vec<ReportItem>> {
    let without_fences: String = final_report
        .lines()
        .filter(|line| !line.trim().starts_with(CODE_FENCE))
        .collect::<Vec<_>>()
        .join("\n");
    let array_start = without_fences.find('[')?;
    let array_end = without_fences.rfind(']')?;
    let report_rows: Vec<Value> =
        serde_json::from_str(without_fences.get(array_start..=array_end)?).ok()?;
    Some(
        report_rows
            .iter()
            .filter_map(Value::as_object)
            .map(|report_row| ReportItem {
                under_heading: None,
                text: report_row
                    .iter()
                    .map(|(field, value)| match value {
                        Value::String(text) => format!("{field}: {text}"),
                        other => format!("{field}: {other}"),
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            })
            .collect(),
    )
}

fn add_line(item_text: &mut String, line: &str) {
    if !item_text.is_empty() {
        item_text.push('\n');
    }
    item_text.push_str(line);
}

fn close_item(
    report_items: &mut Vec<ReportItem>,
    under_heading: &Option<String>,
    item_text: &mut String,
) {
    if item_text.is_empty() {
        return;
    }
    report_items.push(ReportItem {
        under_heading: under_heading.clone(),
        text: std::mem::take(item_text),
    });
}

fn heading_on(trimmed_line: &str) -> Option<String> {
    if trimmed_line.starts_with('#') {
        return Some(trimmed_line.trim_start_matches('#').trim().to_owned());
    }
    let after_the_opening_bold = trimmed_line.strip_prefix("**")?;
    let (bold_text, _) = after_the_opening_bold.split_once("**")?;
    Some(bold_text.trim().to_owned())
}

fn starts_a_list_item_or_table_row(trimmed_line: &str) -> bool {
    if trimmed_line.starts_with('|') {
        return true;
    }
    if LIST_MARKERS
        .iter()
        .any(|list_marker| trimmed_line.starts_with(list_marker))
    {
        return true;
    }
    let after_the_number =
        trimmed_line.trim_start_matches(|character: char| character.is_ascii_digit());
    after_the_number.len() < trimmed_line.len()
        && (after_the_number.starts_with(". ") || after_the_number.starts_with(") "))
}

fn paths_written_in(final_report: &str) -> Vec<String> {
    let mut paths_written: Vec<String> = citations_in(final_report)
        .into_iter()
        .map(|citation| citation.file_as_written)
        .collect();
    paths_written.sort();
    paths_written.dedup();
    paths_written
}

fn with_its_longest_written_path(
    citation: Citation,
    paths_the_report_writes: &[String],
) -> Citation {
    let ends_with_the_cited_file = format!("/{}", citation.file_as_written);
    let longer_paths: Vec<&String> = paths_the_report_writes
        .iter()
        .filter(|path_written| path_written.ends_with(&ends_with_the_cited_file))
        .collect();
    let Some(longest_path) = longer_paths
        .iter()
        .max_by_key(|path_written| path_written.len())
    else {
        return citation;
    };
    let every_longer_path_is_the_same_file = longer_paths
        .iter()
        .all(|path_written| longest_path.ends_with(path_written.as_str()));
    if !every_longer_path_is_the_same_file {
        return citation;
    }
    Citation {
        file_as_written: (*longest_path).clone(),
        ..citation
    }
}

fn shortened_to(text: &str, longest_characters: usize) -> String {
    if text.chars().count() <= longest_characters {
        return text.to_owned();
    }
    let mut shortened: String = text.chars().take(longest_characters).collect();
    shortened.push_str(" [cut here]");
    shortened
}
