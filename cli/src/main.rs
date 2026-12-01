mod parse;
mod store;
mod timestamp;
mod transcript_files;
mod transcript_records;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use clap::{Parser, Subcommand};

use crate::parse::{parse_transcript_file, RecordHandling};
use crate::store::Store;
use crate::transcript_files::transcript_files_under;

const TRANSCRIPTS_FOLDER_UNDER_HOME: &str = ".claude/projects";
const STORE_FILE_UNDER_HOME: &str = ".reeve/reeve.sqlite";
const BYTES_PER_MEGABYTE: f64 = 1_048_576.0;

#[derive(Parser)]
#[command(
    name = "reeve",
    version,
    about = "accounts for where the time and tokens of agent sessions went, from their transcripts"
)]
struct Reeve {
    #[arg(
        long,
        global = true,
        value_name = "FILE",
        help = "the SQLite file reeve keeps, ~/.reeve/reeve.sqlite when left out"
    )]
    store: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(
        about = "read transcripts into the store, each file from where the last parse of it stopped"
    )]
    Parse {
        #[arg(
            value_name = "TRANSCRIPT_OR_FOLDER",
            help = "a session's .jsonl, which brings its subagents, or a folder of them; ~/.claude/projects when left out"
        )]
        paths: Vec<PathBuf>,
        #[arg(
            long,
            help = "delete the store first and read every transcript from its first line"
        )]
        rebuild: bool,
    },
}

#[derive(Default)]
struct ParseRunTotals {
    files_with_new_lines: u64,
    files_read_again_from_their_first_line: u64,
    files_that_failed: u64,
    bytes_added: u64,
    lines_added: u64,
    unparseable_lines: u64,
    synthetic_assistant_entries: u64,
    requests_held_by_another_file: u64,
    tool_results_without_a_call: u64,
    sidechain_entries_in_a_main_thread_file: u64,
    records_not_recognised_by_type: BTreeMap<String, u64>,
}

fn main() -> ExitCode {
    let reeve = Reeve::parse();
    let outcome = match reeve.command {
        Command::Parse { paths, rebuild } => run_parse(reeve.store, paths, rebuild),
    };
    match outcome {
        Ok(exit_code) => exit_code,
        Err(failure) => {
            eprintln!("reeve: {failure}");
            ExitCode::FAILURE
        }
    }
}

fn run_parse(
    store_path: Option<PathBuf>,
    requested_paths: Vec<PathBuf>,
    rebuild: bool,
) -> Result<ExitCode, String> {
    let started = Instant::now();
    let store_path = match store_path {
        Some(store_path) => store_path,
        None => path_under_home(STORE_FILE_UNDER_HOME)?,
    };
    let requested_paths = if requested_paths.is_empty() {
        vec![path_under_home(TRANSCRIPTS_FOLDER_UNDER_HOME)?]
    } else {
        requested_paths
    };
    if rebuild {
        Store::delete(&store_path)?;
    }
    let opened = Store::open(&store_path)?;
    let mut report = String::new();
    if opened.was_emptied_for_a_new_schema {
        report.push_str("the store held an older layout, so it was emptied and every transcript is read from its first line\n");
    }
    let store = opened.store;
    let transcript_files = transcript_files_under(&requested_paths)?;
    let mut totals = ParseRunTotals::default();
    for transcript_file in &transcript_files {
        match parse_transcript_file(&store, transcript_file) {
            Ok(file_outcome) => {
                if file_outcome.lines_added > 0 {
                    totals.files_with_new_lines += 1;
                }
                if file_outcome.was_read_again_from_its_first_line {
                    totals.files_read_again_from_their_first_line += 1;
                }
                totals.bytes_added += file_outcome.bytes_added;
                totals.lines_added += file_outcome.lines_added;
                totals.unparseable_lines += file_outcome.unparseable_lines;
                totals.synthetic_assistant_entries += file_outcome.synthetic_assistant_entries;
                totals.requests_held_by_another_file += file_outcome.requests_held_by_another_file;
                totals.tool_results_without_a_call += file_outcome.tool_results_without_a_call;
                totals.sidechain_entries_in_a_main_thread_file +=
                    file_outcome.sidechain_entries_in_a_main_thread_file;
                for (record_type, tally) in file_outcome.record_type_tallies {
                    if tally.handling == RecordHandling::NotRecognised {
                        *totals
                            .records_not_recognised_by_type
                            .entry(record_type)
                            .or_default() += tally.record_count;
                    }
                }
            }
            Err(failure) => {
                totals.files_that_failed += 1;
                eprintln!("reeve: {failure}");
            }
        }
    }
    describe_parse_run(
        &mut report,
        &store,
        &store_path,
        transcript_files.len(),
        &totals,
        started.elapsed().as_secs_f64(),
    )?;
    print_to_standard_output(&report);
    Ok(if totals.files_that_failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn print_to_standard_output(text: &str) {
    let _ = std::io::stdout().lock().write_all(text.as_bytes());
}

fn describe_parse_run(
    report: &mut String,
    store: &Store,
    store_path: &Path,
    transcript_file_count: usize,
    totals: &ParseRunTotals,
    elapsed_seconds: f64,
) -> Result<(), String> {
    let _ = writeln!(
        report,
        "read {} new lines ({:.1} MB) from {} of {} transcript files in {:.1} s",
        with_thousands_separators(totals.lines_added),
        totals.bytes_added as f64 / BYTES_PER_MEGABYTE,
        with_thousands_separators(totals.files_with_new_lines),
        with_thousands_separators(transcript_file_count as u64),
        elapsed_seconds
    );
    let _ = writeln!(report, "store {}", store_path.display());
    for (table_name, row_count) in store.table_row_counts()? {
        let _ = writeln!(
            report,
            "  {table_name:<16} {:>12}",
            with_thousands_separators(row_count)
        );
    }
    let oddities = [
        ("transcript files that failed", totals.files_that_failed),
        (
            "transcript files that shrank and were read again from their first line",
            totals.files_read_again_from_their_first_line,
        ),
        ("lines that could not be read", totals.unparseable_lines),
        (
            "assistant entries the harness wrote itself, not counted as requests",
            totals.synthetic_assistant_entries,
        ),
        (
            "requests already held by another transcript file, not counted twice",
            totals.requests_held_by_another_file,
        ),
        (
            "tool results with no tool call",
            totals.tool_results_without_a_call,
        ),
        (
            "subagent entries inside a main thread file",
            totals.sidechain_entries_in_a_main_thread_file,
        ),
    ];
    for (oddity, count) in oddities {
        if count > 0 {
            let _ = writeln!(report, "{}: {}", oddity, with_thousands_separators(count));
        }
    }
    if totals.records_not_recognised_by_type.is_empty() {
        report.push_str("every record type was recognised\n");
    } else {
        report.push_str("record types not recognised:\n");
        for (record_type, record_count) in &totals.records_not_recognised_by_type {
            let _ = writeln!(
                report,
                "  {record_type:<32} {:>10}",
                with_thousands_separators(*record_count)
            );
        }
    }
    Ok(())
}

fn path_under_home(path_under_home: &str) -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(path_under_home))
        .ok_or_else(|| "HOME is not set, so name the path".to_owned())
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
