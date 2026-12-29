use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::common::agent_runs::settle_agent_runs;
use crate::common::attribution::attribute_agent;
use crate::common::charkol_tasks::{read_charkol_run_files, CharkolRunFilesRead};
use crate::common::default_places::{charkol_dev_logs_folder, squire_runs_folder};
use crate::common::kept_lines::{has_a_dictionary, train_dictionaries, LinePacker, LineUnpacker};
use crate::common::parse::{
    parse_transcript_file, read_kept_lines_again, FileParseOutcome, RecordHandling,
};
use crate::common::rereading::measure_rereading;
use crate::common::secrets::without_secrets;
use crate::common::squire_runs::link_launches_through_squire_runs;
use crate::common::store::Store;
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

pub struct AgentWithNewLines {
    pub session_id: String,
    pub agent_id: String,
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
    let agents = keep_new_lines(store, &transcript_files, &mut run)?;
    link_launches_and_settle(store, &agents, &mut run);
    account_for(store, &agents, &mut run);
    run.elapsed_seconds = started.elapsed().as_secs_f64();
    Ok(run)
}

pub fn keep_new_lines(
    store: &Store,
    transcript_files: &[TranscriptFile],
    run: &mut ParseRun,
) -> Result<Vec<AgentWithNewLines>, String> {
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
                    agents.push(AgentWithNewLines {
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

pub fn link_launches_and_settle(store: &Store, agents: &[AgentWithNewLines], run: &mut ParseRun) {
    if let Err(failure) = squire_runs_folder().and_then(|squire_runs_folder| {
        link_launches_through_squire_runs(store, &squire_runs_folder)
    }) {
        eprintln!("reeve: {failure}");
    }
    settle(store, agents, run);
}

pub fn settle(store: &Store, agents: &[AgentWithNewLines], run: &mut ParseRun) {
    let agent_ids: HashSet<String> = agents.iter().map(|agent| agent.agent_id.clone()).collect();
    if let Err(failure) = settle_agent_runs(store, &agent_ids) {
        run.note_failure(&failure);
    }
}

pub fn account_for(store: &Store, agents: &[AgentWithNewLines], run: &mut ParseRun) {
    let mut sessions: BTreeSet<&str> = BTreeSet::new();
    for agent in agents {
        sessions.insert(&agent.session_id);
        if let Err(failure) = attribute_agent(store, &agent.session_id, &agent.agent_id) {
            run.note_failure(&failure);
        }
    }
    for session_id in sessions {
        if let Err(failure) = measure_rereading(store, session_id) {
            run.note_failure(&failure);
        }
    }
    match charkol_dev_logs_folder()
        .and_then(|logs_folder| read_charkol_run_files(store, &logs_folder))
    {
        Ok(charkol_run_files) => run.charkol_run_files = charkol_run_files,
        Err(failure) => run.note_failure(&failure),
    }
}

pub fn make_the_tables_again(store: &Store) -> Result<ParseRun, String> {
    let started = Instant::now();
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
    let mut agents = Vec::new();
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
                agents.push(AgentWithNewLines {
                    session_id: transcript_file.session_id,
                    agent_id: transcript_file.agent_id,
                });
            }
            Err(failure) => run.note_failure(&failure),
        }
    }
    link_launches_and_settle(store, &agents, &mut run);
    account_for(store, &agents, &mut run);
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
