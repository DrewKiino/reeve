use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::common::agent_runs::settle_agent_runs;
use crate::common::attribution::{attribute_agent, NewPieces};
use crate::common::charkol_tasks::{read_charkol_run_files, CharkolRunFilesRead};
use crate::common::default_places::{charkol_dev_logs_folder, squire_runs_folder};
use crate::common::kept_lines::{has_a_dictionary, train_dictionaries, LinePacker, LineUnpacker};
use crate::common::parse::{
    parse_transcript_file, read_kept_lines_again, FileParseOutcome, RecordHandling,
};
use crate::common::rereading::measure_rereading;
use crate::common::secrets::without_secrets;
use crate::common::squire_runs::{link_new_launches, record_every_squire_run};
use crate::common::store::{AwaitingAccounting, Store};
use crate::common::transcript_files::{transcript_files_under, TranscriptFile};

const BYTES_PER_MEGABYTE: f64 = 1_048_576.0;
const MOST_FILES_SAMPLED: usize = 60;
const LINES_SAMPLED_FROM_A_FILE: usize = 300;

#[derive(Default)]
pub struct ParseRun {
    pub transcript_file_count: u64,
    pub files_with_new_lines: u64,
    pub files_read_again_from_their_first_line: u64,
    pub files_that_failed: u64,
    pub bytes_added: u64,
    pub lines_added: u64,
    pub lines_never_seen_before: u64,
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
    keep_new_lines(store, &transcript_files, &mut run)?;
    settle_and_account_for_everything(store, &mut run)?;
    run.elapsed_seconds = started.elapsed().as_secs_f64();
    Ok(run)
}

pub fn keep_new_lines(
    store: &Store,
    transcript_files: &[TranscriptFile],
    run: &mut ParseRun,
) -> Result<Vec<AwaitingAccounting>, String> {
    if !has_a_dictionary(store.connection())? {
        train_dictionaries(store.connection(), sample_lines_of(transcript_files))?;
    }
    let mut line_packer = LinePacker::new(store.connection())?;
    let mut agents = Vec::new();
    for transcript_file in transcript_files {
        match parse_transcript_file(store, &mut line_packer, transcript_file) {
            Ok(file_outcome) => {
                if file_outcome.lines_added > 0 {
                    run.files_with_new_lines += 1;
                }
                if file_outcome.lines_never_seen_before > 0 {
                    agents.push(AwaitingAccounting {
                        session_id: transcript_file.session_id.clone(),
                        agent_id: transcript_file.agent_id.clone(),
                    });
                }
                run.add_a_file(file_outcome);
            }
            Err(failure) => run.note_failure(&failure),
        }
    }
    Ok(agents)
}

pub fn read_every_run_file(store: &Store, run: &mut ParseRun) {
    if let Err(failure) = squire_runs_folder()
        .and_then(|squire_runs_folder| record_every_squire_run(store, &squire_runs_folder))
    {
        run.note_failure(&failure);
    }
    match charkol_dev_logs_folder()
        .and_then(|logs_folder| read_charkol_run_files(store, &logs_folder))
    {
        Ok(charkol_run_files) => run.charkol_run_files = charkol_run_files,
        Err(failure) => run.note_failure(&failure),
    }
}

pub fn settle(store: &Store, run: &mut ParseRun) {
    if let Err(failure) = squire_runs_folder()
        .and_then(|squire_runs_folder| link_new_launches(store, &squire_runs_folder))
        .and_then(|()| settle_agent_runs(store))
    {
        run.note_failure(&failure);
    }
}

pub fn account_for(store: &Store, agents: Vec<AwaitingAccounting>, run: &mut ParseRun) {
    if agents.is_empty() {
        return;
    }
    if let Err(failure) = store.index_every_place() {
        run.note_failure(&failure);
        return;
    }
    let mut agents_by_session: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for agent in agents {
        agents_by_session
            .entry(agent.session_id)
            .or_default()
            .push(agent.agent_id);
    }
    for (session_id, agent_ids) in agents_by_session {
        if let Err(failure) = account_for_a_session(store, &session_id, &agent_ids) {
            run.note_failure(&failure);
        }
    }
}

fn account_for_a_session(
    store: &Store,
    session_id: &str,
    agent_ids: &[String],
) -> Result<(), String> {
    store.begin()?;
    let accounted = agent_ids
        .iter()
        .map(|agent_id| {
            store.note_that_it_was_accounted(agent_id)?;
            attribute_agent(store.connection(), session_id, agent_id)
        })
        .collect::<Result<Vec<NewPieces>, String>>()
        .and_then(|new_pieces| measure_rereading(store.connection(), session_id, &new_pieces));
    match accounted {
        Ok(()) => store.commit(),
        Err(failure) => {
            store.roll_back();
            Err(failure)
        }
    }
}

fn settle_and_account_for_everything(store: &Store, run: &mut ParseRun) -> Result<(), String> {
    read_every_run_file(store, run);
    settle(store, run);
    account_for(store, store.agents_awaiting_accounting()?, run);
    Ok(())
}

pub fn make_the_tables_again(store: &Store) -> Result<ParseRun, String> {
    let started = Instant::now();
    store.expect_many_writes(true)?;
    store.begin()?;
    if let Err(failure) = store.clear_the_tables_made_from_lines() {
        store.roll_back();
        return Err(failure);
    }
    store.commit()?;
    let kept_files = store.kept_transcript_files()?;
    let mut run = ParseRun {
        transcript_file_count: kept_files.len() as u64,
        ..ParseRun::default()
    };
    let line_unpacker = LineUnpacker::default();
    let mut records_read_again = HashSet::new();
    for (transcript_file_id, transcript_file) in kept_files {
        match read_kept_lines_again(
            store,
            &line_unpacker,
            &transcript_file,
            transcript_file_id,
            &mut records_read_again,
        ) {
            Ok(mut file_outcome) => {
                file_outcome.lines_added = file_outcome.lines_never_seen_before;
                run.add_a_file(file_outcome);
            }
            Err(failure) => run.note_failure(&failure),
        }
    }
    settle_and_account_for_everything(store, &mut run)?;
    store.note_that_its_tables_are_made()?;
    store.expect_many_writes(false)?;
    run.elapsed_seconds = started.elapsed().as_secs_f64();
    Ok(run)
}

fn sample_lines_of(transcript_files: &[TranscriptFile]) -> impl Iterator<Item = Vec<u8>> + '_ {
    let files_between_samples = (transcript_files.len() / MOST_FILES_SAMPLED).max(1);
    transcript_files
        .iter()
        .step_by(files_between_samples)
        .filter_map(|transcript_file| File::open(&transcript_file.path).ok())
        .flat_map(|file| {
            BufReader::new(file)
                .split(b'\n')
                .take(LINES_SAMPLED_FROM_A_FILE)
                .filter_map(Result::ok)
        })
        .map(|line| without_secrets(&line).into_owned())
}

impl ParseRun {
    fn note_failure(&mut self, failure: &str) {
        self.files_that_failed += 1;
        eprintln!("reeve: {failure}");
    }

    fn add_a_file(&mut self, file_outcome: FileParseOutcome) {
        if file_outcome.was_read_again_from_its_first_line {
            self.files_read_again_from_their_first_line += 1;
        }
        self.bytes_added += file_outcome.bytes_added;
        self.lines_added += file_outcome.lines_added;
        self.lines_never_seen_before += file_outcome.lines_never_seen_before;
        self.unparseable_lines += file_outcome.unparseable_lines;
        self.synthetic_assistant_entries += file_outcome.synthetic_assistant_entries;
        self.requests_held_by_another_file += file_outcome.requests_held_by_another_file;
        self.tool_results_without_a_call += file_outcome.tool_results_without_a_call;
        self.sidechain_entries_in_a_main_thread_file +=
            file_outcome.sidechain_entries_in_a_main_thread_file;
        for (record_type, tally) in file_outcome.record_type_tallies {
            if tally.handling == RecordHandling::NotRecognised {
                *self
                    .records_not_recognised_by_type
                    .entry(record_type)
                    .or_default() += tally.record_count;
            }
        }
    }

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
        if !self
            .charkol_run_files
            .run_files_gone_since_the_last_parse
            .is_empty()
        {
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
