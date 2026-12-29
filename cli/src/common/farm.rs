use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::common::claude_folders::{add_claude_folder, claude_folders};
use crate::common::default_places::{path_under_home, usual_store_path};
use crate::common::parse_run::{
    account_for, keep_new_lines, link_launches_and_settle, make_the_tables_again,
    read_new_transcript_lines, settle, AgentWithNewLines, ParseRun,
};
use crate::common::store::Store;
use crate::common::transcript_files::{transcript_files_under, TranscriptFile};
use crate::common::writing_turn::{beside_the_store, WritingTurn};
use crate::sys::{is_set_to_run, run_from_now_on, stop_running, BackgroundJob};

const CLAUDE_FOLDER_WATCHED_FROM_THE_START: &str = ".claude";
const TIME_BETWEEN_LOOKS: Duration = Duration::from_secs(2);
const TIME_BETWEEN_NOTES: Duration = Duration::from_secs(10);
const TIME_BETWEEN_SETTLINGS: Duration = Duration::from_secs(10);
const QUIET_BEFORE_ACCOUNTING: Duration = Duration::from_secs(60);
const LONGEST_WITHOUT_ACCOUNTING: Duration = Duration::from_secs(15 * 60);
const TIME_BEFORE_A_FAILED_FILE_IS_TRIED_AGAIN: Duration = Duration::from_secs(60);
const LONGEST_WAIT_FOR_THE_FARM: Duration = Duration::from_secs(20);
const TIME_BETWEEN_CHECKS_ON_THE_FARM: Duration = Duration::from_millis(250);
const FARM_NOTE_SUFFIX: &str = ".farm.json";
const FARM_LOG_SUFFIX: &str = ".farm.log";
const JOB_NAME: &str = "dev.reeve.farm";

#[derive(Serialize, Deserialize)]
struct FarmNote {
    process_id: u32,
    last_look_ms: u64,
}

struct WaitingForAccounting {
    session_id: String,
    since: Instant,
    last_growth: Instant,
}

pub struct FarmStatus {
    pub is_set_to_run: bool,
    pub is_running: bool,
    pub last_look_ms: Option<u64>,
    pub folders: Vec<FolderStatus>,
}

pub struct FolderStatus {
    pub name: String,
    pub transcripts_folder: PathBuf,
    pub transcript_files: usize,
    pub bytes_not_read_yet: u64,
}

pub fn watch_the_usual_folder_when_none_is(store: &Store) -> Result<(), String> {
    if claude_folders(store)?.is_empty() {
        let usual_folder = path_under_home(CLAUDE_FOLDER_WATCHED_FROM_THE_START)?;
        if usual_folder.is_dir() {
            add_claude_folder(store, &usual_folder, None)?;
        }
    }
    Ok(())
}

pub fn start_farm(store_path: &Path) -> Result<(), String> {
    watch_the_usual_folder_when_none_is(&Store::open(store_path)?.store)?;
    run_from_now_on(&background_job(store_path)?)
}

pub fn stop_farm(store_path: &Path) -> Result<(), String> {
    stop_running(&background_job(store_path)?)
}

pub fn farm_log(store_path: &Path) -> PathBuf {
    beside_the_store(store_path, FARM_LOG_SUFFIX)
}

fn background_job(store_path: &Path) -> Result<BackgroundJob, String> {
    let program = std::env::current_exe()
        .map_err(|error| format!("reeve cannot find its own program: {error}"))?;
    let is_the_usual_store = usual_store_path()? == store_path;
    let name = if is_the_usual_store {
        JOB_NAME.to_owned()
    } else {
        let store_digest = blake3::hash(store_path.display().to_string().as_bytes());
        format!("{JOB_NAME}.{}", &store_digest.to_hex()[..12])
    };
    Ok(BackgroundJob {
        name,
        program,
        arguments: vec![
            "--store".to_owned(),
            store_path.display().to_string(),
            "farm".to_owned(),
            "run".to_owned(),
        ],
        log_path: farm_log(store_path),
        stop_request_path: beside_the_store(store_path, ".farm-stop"),
    })
}

pub fn run_farm(store_path: &Path) -> Result<(), String> {
    let _turn =
        WritingTurn::take(store_path)?.ok_or("another reeve is already writing to this store")?;
    let stop_request_path = background_job(store_path)?.stop_request_path;
    let _ = fs::remove_file(&stop_request_path);
    let opened = Store::open(store_path)?;
    if opened.must_make_its_tables_again {
        make_the_tables_again(&opened.store)?;
    }
    let mut farm = Farm {
        store: &opened.store,
        store_path,
        lengths_read: HashMap::new(),
        waiting: HashMap::new(),
        grown_since_settling: Vec::new(),
        holds_a_new_file: true,
        last_settling: None,
        last_note: None,
        last_failure: None,
    };
    while !stop_request_path.exists() {
        farm.look()?;
        thread::sleep(TIME_BETWEEN_LOOKS);
    }
    Ok(())
}

pub fn have_a_transcript_read(store_path: &Path, transcript: &Path) -> Result<(), String> {
    let transcript = &fs::canonicalize(transcript)
        .map_err(|error| format!("{} cannot be read: {error}", transcript.display()))?;
    let started = Instant::now();
    loop {
        if let Some(_turn) = WritingTurn::take(store_path)? {
            let opened = Store::open(store_path)?;
            if opened.must_make_its_tables_again {
                make_the_tables_again(&opened.store)?;
            }
            read_new_transcript_lines(&opened.store, &[transcript.to_owned()])?;
            return Ok(());
        }
        if holds_every_line_of(store_path, transcript).unwrap_or(false) {
            return Ok(());
        }
        if started.elapsed() >= LONGEST_WAIT_FOR_THE_FARM {
            return Err(format!(
                "the farm has not read {} yet; `reeve status` shows the folders it watches",
                transcript.display()
            ));
        }
        thread::sleep(TIME_BETWEEN_CHECKS_ON_THE_FARM);
    }
}

fn holds_every_line_of(store_path: &Path, transcript: &Path) -> Result<bool, String> {
    let length = fs::metadata(transcript)
        .map_err(|error| format!("{} cannot be measured: {error}", transcript.display()))?
        .len();
    let bytes_read = Store::open(store_path)?.store.bytes_read_by_path()?;
    Ok(bytes_read
        .get(&transcript.display().to_string())
        .is_some_and(|bytes_read| *bytes_read >= length))
}

struct Farm<'farm> {
    store: &'farm Store,
    store_path: &'farm Path,
    lengths_read: HashMap<PathBuf, u64>,
    waiting: HashMap<String, WaitingForAccounting>,
    grown_since_settling: Vec<AgentWithNewLines>,
    holds_a_new_file: bool,
    last_settling: Option<Instant>,
    last_note: Option<Instant>,
    last_failure: Option<Instant>,
}

impl Farm<'_> {
    fn look(&mut self) -> Result<(), String> {
        if self
            .last_failure
            .is_some_and(|failure| failure.elapsed() >= TIME_BEFORE_A_FAILED_FILE_IS_TRIED_AGAIN)
        {
            self.lengths_read.clear();
            self.last_failure = None;
        }
        let mut run = ParseRun::default();
        let grown_files = self.files_that_grew()?;
        if !grown_files.is_empty() {
            let agents = keep_new_lines(self.store, &grown_files, &mut run)?;
            let now = Instant::now();
            for agent in agents {
                self.waiting
                    .entry(agent.agent_id.clone())
                    .and_modify(|waiting| waiting.last_growth = now)
                    .or_insert_with(|| WaitingForAccounting {
                        session_id: agent.session_id.clone(),
                        since: now,
                        last_growth: now,
                    });
                self.grown_since_settling.push(agent);
            }
        }
        self.settle_when_due(&mut run);
        self.account_when_due(&mut run);
        if run.files_that_failed > 0 {
            self.last_failure = Some(Instant::now());
        }
        self.leave_a_note();
        Ok(())
    }

    fn files_that_grew(&mut self) -> Result<Vec<TranscriptFile>, String> {
        let folders: Vec<PathBuf> = claude_folders(self.store)?
            .into_iter()
            .map(|folder| folder.transcripts_folder)
            .filter(|folder| folder.is_dir())
            .collect();
        let mut grown_files = Vec::new();
        for transcript_file in transcript_files_under(&folders)? {
            let Ok(length) = fs::metadata(&transcript_file.path).map(|metadata| metadata.len())
            else {
                continue;
            };
            match self
                .lengths_read
                .insert(transcript_file.path.clone(), length)
            {
                Some(length_read) if length_read == length => {}
                Some(_) => grown_files.push(transcript_file),
                None => {
                    self.holds_a_new_file = true;
                    grown_files.push(transcript_file);
                }
            }
        }
        Ok(grown_files)
    }

    fn settle_when_due(&mut self, run: &mut ParseRun) {
        let is_due = self
            .last_settling
            .is_none_or(|settling| settling.elapsed() >= TIME_BETWEEN_SETTLINGS);
        if self.grown_since_settling.is_empty() || !is_due {
            return;
        }
        let grown = std::mem::take(&mut self.grown_since_settling);
        if std::mem::take(&mut self.holds_a_new_file) {
            link_launches_and_settle(self.store, &grown, run);
        } else {
            settle(self.store, &grown, run);
        }
        self.last_settling = Some(Instant::now());
    }

    fn account_when_due(&mut self, run: &mut ParseRun) {
        let due: HashSet<String> = self
            .waiting
            .iter()
            .filter(|(_, waiting)| {
                waiting.last_growth.elapsed() >= QUIET_BEFORE_ACCOUNTING
                    || waiting.since.elapsed() >= LONGEST_WITHOUT_ACCOUNTING
            })
            .map(|(agent_id, _)| agent_id.clone())
            .collect();
        if due.is_empty() {
            return;
        }
        let agents: Vec<AgentWithNewLines> = due
            .into_iter()
            .filter_map(|agent_id| {
                let waiting = self.waiting.remove(&agent_id)?;
                Some(AgentWithNewLines {
                    session_id: waiting.session_id,
                    agent_id,
                })
            })
            .collect();
        account_for(self.store, &agents, run);
    }

    fn leave_a_note(&mut self) {
        if self
            .last_note
            .is_some_and(|note| note.elapsed() < TIME_BETWEEN_NOTES)
        {
            return;
        }
        let note = FarmNote {
            process_id: std::process::id(),
            last_look_ms: milliseconds_since_1970(),
        };
        if let Ok(note) = serde_json::to_vec(&note) {
            let _ = fs::write(beside_the_store(self.store_path, FARM_NOTE_SUFFIX), note);
        }
        self.last_note = Some(Instant::now());
    }
}

pub fn farm_status(store_path: &Path) -> Result<FarmStatus, String> {
    let is_running = WritingTurn::take(store_path)?.is_none();
    let last_look_ms = fs::read(beside_the_store(store_path, FARM_NOTE_SUFFIX))
        .ok()
        .and_then(|note| serde_json::from_slice::<FarmNote>(&note).ok())
        .map(|note| note.last_look_ms);
    let mut folders = Vec::new();
    if store_path.exists() {
        let store = Store::open(store_path)?.store;
        let bytes_read = store.bytes_read_by_path()?;
        for folder in claude_folders(&store)? {
            let transcript_files = if folder.transcripts_folder.is_dir() {
                transcript_files_under(std::slice::from_ref(&folder.transcripts_folder))?
            } else {
                Vec::new()
            };
            let bytes_not_read_yet = transcript_files
                .iter()
                .map(|transcript_file| {
                    let length =
                        fs::metadata(&transcript_file.path).map_or(0, |metadata| metadata.len());
                    let read = bytes_read
                        .get(&transcript_file.path.display().to_string())
                        .copied()
                        .unwrap_or(0);
                    length.saturating_sub(read)
                })
                .sum();
            folders.push(FolderStatus {
                name: folder.name,
                transcripts_folder: folder.transcripts_folder,
                transcript_files: transcript_files.len(),
                bytes_not_read_yet,
            });
        }
    }
    Ok(FarmStatus {
        is_set_to_run: is_set_to_run(&background_job(store_path)?),
        is_running,
        last_look_ms,
        folders,
    })
}

pub fn milliseconds_since_1970() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}
