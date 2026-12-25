use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::common::attribution::attribute_agent;
use crate::common::charkol_tasks::{read_charkol_run_files, CharkolRunFilesRead};
use crate::common::default_places::{charkol_dev_logs_folder, squire_runs_folder};
use crate::common::parse::{parse_transcript_file, RecordHandling};
use crate::common::rereading::measure_rereading;
use crate::common::squire_runs::link_launches_through_squire_runs;
use crate::common::store::Store;
use crate::common::transcript_files::transcript_files_under;

const BYTES_PER_MEGABYTE: f64 = 1_048_576.0;

#[derive(Default)]
pub struct ParseRun {
    pub transcript_file_count: u64,
    pub files_with_new_lines: u64,
    pub files_read_again_from_their_first_line: u64,
    pub files_that_failed: u64,
    pub bytes_added: u64,
    pub lines_added: u64,
    pub unparseable_lines: u64,
    pub synthetic_assistant_entries: u64,
    pub requests_held_by_another_file: u64,
    pub tool_results_without_a_call: u64,
    pub sidechain_entries_in_a_main_thread_file: u64,
    pub records_not_recognised_by_type: BTreeMap<String, u64>,
    pub charkol_run_files: CharkolRunFilesRead,
    pub elapsed_seconds: f64,
}

pub fn read_new_transcript_lines(
    store: &Store,
    requested_paths: &[PathBuf],
) -> Result<ParseRun, String> {
    let started = Instant::now();
    let transcript_files = transcript_files_under(requested_paths)?;
    let mut run = ParseRun {
        transcript_file_count: transcript_files.len() as u64,
        ..ParseRun::default()
    };
    let mut sessions_with_new_lines: BTreeSet<&str> = BTreeSet::new();
    for transcript_file in &transcript_files {
        match parse_transcript_file(store, transcript_file) {
            Ok(file_outcome) => {
                if file_outcome.lines_added > 0 {
                    run.files_with_new_lines += 1;
                    sessions_with_new_lines.insert(&transcript_file.session_id);
                    if let Err(failure) = attribute_agent(
                        store,
                        &transcript_file.session_id,
                        &transcript_file.agent_id,
                    ) {
                        run.files_that_failed += 1;
                        eprintln!("reeve: {failure}");
                    }
                }
                if file_outcome.was_read_again_from_its_first_line {
                    run.files_read_again_from_their_first_line += 1;
                }
                run.bytes_added += file_outcome.bytes_added;
                run.lines_added += file_outcome.lines_added;
                run.unparseable_lines += file_outcome.unparseable_lines;
                run.synthetic_assistant_entries += file_outcome.synthetic_assistant_entries;
                run.requests_held_by_another_file += file_outcome.requests_held_by_another_file;
                run.tool_results_without_a_call += file_outcome.tool_results_without_a_call;
                run.sidechain_entries_in_a_main_thread_file +=
                    file_outcome.sidechain_entries_in_a_main_thread_file;
                for (record_type, tally) in file_outcome.record_type_tallies {
                    if tally.handling == RecordHandling::NotRecognised {
                        *run.records_not_recognised_by_type
                            .entry(record_type)
                            .or_default() += tally.record_count;
                    }
                }
            }
            Err(failure) => {
                run.files_that_failed += 1;
                eprintln!("reeve: {failure}");
            }
        }
    }
    for session_id in sessions_with_new_lines {
        if let Err(failure) = measure_rereading(store, session_id) {
            run.files_that_failed += 1;
            eprintln!("reeve: {failure}");
        }
    }
    if let Err(failure) = squire_runs_folder().and_then(|squire_runs_folder| {
        link_launches_through_squire_runs(store, &squire_runs_folder)
    }) {
        eprintln!("reeve: {failure}");
    }
    match charkol_dev_logs_folder()
        .and_then(|logs_folder| read_charkol_run_files(store, &logs_folder))
    {
        Ok(charkol_run_files) => run.charkol_run_files = charkol_run_files,
        Err(failure) => {
            run.files_that_failed += 1;
            eprintln!("reeve: {failure}");
        }
    }
    run.elapsed_seconds = started.elapsed().as_secs_f64();
    Ok(run)
}

impl ParseRun {
    pub fn headline(&self) -> String {
        format!(
            "read {} new lines ({:.1} MB) from {} of {} transcript files in {:.1} s",
            with_thousands_separators(self.lines_added),
            self.bytes_added as f64 / BYTES_PER_MEGABYTE,
            with_thousands_separators(self.files_with_new_lines),
            with_thousands_separators(self.transcript_file_count),
            self.elapsed_seconds
        )
    }

    pub fn describe(&self, store: &Store, store_path: &Path) -> Result<String, String> {
        let mut description = self.headline();
        let _ = writeln!(
            description,
            "\nread {} new lines from {} Charkol run files, adding {} task rows",
            with_thousands_separators(self.charkol_run_files.lines_added),
            with_thousands_separators(self.charkol_run_files.run_files_with_new_lines),
            with_thousands_separators(self.charkol_run_files.task_rows_added)
        );
        let _ = writeln!(description, "store {}", store_path.display());
        for (table_name, row_count) in store.table_row_counts()? {
            let _ = writeln!(
                description,
                "  {table_name:<20} {:>12}",
                with_thousands_separators(row_count)
            );
        }
        let oddities = [
            ("transcript files that failed", self.files_that_failed),
            (
                "transcript files that shrank and were read again from their first line",
                self.files_read_again_from_their_first_line,
            ),
            ("lines that could not be read", self.unparseable_lines),
            (
                "assistant entries the harness wrote itself, not counted as requests",
                self.synthetic_assistant_entries,
            ),
            (
                "requests already held by another transcript file, not counted twice",
                self.requests_held_by_another_file,
            ),
            (
                "tool results with no tool call",
                self.tool_results_without_a_call,
            ),
            (
                "subagent entries inside a main thread file",
                self.sidechain_entries_in_a_main_thread_file,
            ),
            (
                "Charkol task lines that could not be read",
                self.charkol_run_files.task_lines_that_could_not_be_read,
            ),
        ];
        for (oddity, count) in oddities {
            if count > 0 {
                let _ = writeln!(
                    description,
                    "{}: {}",
                    oddity,
                    with_thousands_separators(count)
                );
            }
        }
        if !self.charkol_run_files.run_files_gone_since_the_last_parse.is_empty() {
            description.push_str(
                "Charkol run files removed since the last parse, so any lines written to them after it are lost:\n",
            );
            for run in &self.charkol_run_files.run_files_gone_since_the_last_parse {
                let _ = writeln!(description, "  {run}");
            }
        }
        if self.records_not_recognised_by_type.is_empty() {
            description.push_str("every record type was recognised\n");
        } else {
            description.push_str("record types not recognised:\n");
            for (record_type, record_count) in &self.records_not_recognised_by_type {
                let _ = writeln!(
                    description,
                    "  {record_type:<32} {:>10}",
                    with_thousands_separators(*record_count)
                );
            }
        }
        Ok(description)
    }
}

fn with_thousands_separators(number: u64) -> String {
    let digits = number.to_string();
    let mut separated = String::with_capacity(digits.len() + digits.len() / 3);
    for (digit_position, digit) in digits.chars().enumerate() {
        if digit_position > 0 && (digits.len() - digit_position).is_multiple_of(3) {
            separated.push(',');
        }
        separated.push(digit);
    }
    separated
}
