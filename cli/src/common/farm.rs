use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::common::claude_folders::{add_claude_folder, claude_folders};
use crate::common::database::{Database, PendingAttribution};
use crate::common::default_paths::{default_database_path, path_under_home};
use crate::common::parse_run::{
    attribute_agents, ingest_new_lines, read_every_run_file, read_new_transcript_lines,
    rebuild_derived_tables, update_launches_and_agent_runs, ParseRun,
};
use crate::common::transcript_files::{
    transcript_files_at, transcript_files_under, TranscriptFile,
};
use crate::common::transcript_watch::TranscriptWatch;
use crate::common::write_lock::{database_sibling_path, WriteLock};
use crate::sys::{install_and_start, is_installed, stop_and_uninstall, BackgroundJob};

const DEFAULT_CLAUDE_FOLDER: &str = ".claude";
const POLL_INTERVAL: Duration = Duration::from_secs(10);
const STOP_CHECK_INTERVAL: Duration = Duration::from_secs(2);
const FULL_SCAN_INTERVAL: Duration = Duration::from_secs(5 * 60);
const MAX_RECENT_FILES: usize = 10;
const STATUS_WRITE_INTERVAL: Duration = Duration::from_secs(10);
const AGENT_RUN_UPDATE_INTERVAL: Duration = Duration::from_secs(10);
const ATTRIBUTION_DEBOUNCE: Duration = Duration::from_secs(60);
const ATTRIBUTION_MAX_DELAY: Duration = Duration::from_secs(15 * 60);
const RETRY_DELAY: Duration = Duration::from_secs(60);
const FARM_WAIT_TIMEOUT: Duration = Duration::from_secs(20);
const FARM_WAIT_POLL_INTERVAL: Duration = Duration::from_millis(250);
const FARM_STATUS_FILE_SUFFIX: &str = ".farm.json";
const FARM_LOG_SUFFIX: &str = ".farm.log";
const JOB_NAME: &str = "dev.reeve.farm";

#[derive(Serialize, Deserialize)]
struct FarmStatusFile {
    process_id: u32,
    last_poll_ms: u64,
}

struct QueuedAttribution {
    session_id: String,
    since: Instant,
    last_growth: Instant,
}

pub struct FarmStatus {
    pub is_installed: bool,
    pub is_running: bool,
    pub last_poll_ms: Option<u64>,
    pub folders: Vec<FolderStatus>,
}

pub struct FolderStatus {
    pub name: String,
    pub transcripts_folder: PathBuf,
    pub transcript_files: usize,
    pub bytes_not_read_yet: u64,
}

pub fn ensure_default_folder_watched(database: &Database) -> Result<(), String> {
    if claude_folders(database)?.is_empty() {
        let default_folder = path_under_home(DEFAULT_CLAUDE_FOLDER)?;
        if default_folder.is_dir() {
            add_claude_folder(database, &default_folder, None)?;
        }
    }
    Ok(())
}

pub fn start_farm(database_path: &Path) -> Result<(), String> {
    ensure_default_folder_watched(&Database::open(database_path)?.database)?;
    install_and_start(&background_job(database_path)?)
}

pub fn stop_farm(database_path: &Path) -> Result<(), String> {
    stop_and_uninstall(&background_job(database_path)?)
}

pub fn farm_log(database_path: &Path) -> PathBuf {
    database_sibling_path(database_path, FARM_LOG_SUFFIX)
}

fn background_job(database_path: &Path) -> Result<BackgroundJob, String> {
    let program = std::env::current_exe()
        .map_err(|error| format!("reeve cannot find its own program: {error}"))?;
    let is_default_database = default_database_path()? == database_path;
    let name = if is_default_database {
        JOB_NAME.to_owned()
    } else {
        let database_digest = blake3::hash(database_path.display().to_string().as_bytes());
        format!("{JOB_NAME}.{}", &database_digest.to_hex()[..12])
    };
    Ok(BackgroundJob {
        name,
        program,
        arguments: vec![
            "--database".to_owned(),
            database_path.display().to_string(),
            "farm".to_owned(),
            "run".to_owned(),
        ],
        log_path: farm_log(database_path),
        stop_request_path: database_sibling_path(database_path, ".farm-stop"),
    })
}

pub fn run_farm(database_path: &Path) -> Result<(), String> {
    let _lock = WriteLock::take(database_path)?
        .ok_or("another reeve is already writing to this database")?;
    let stop_request_path = background_job(database_path)?.stop_request_path;
    let _ = fs::remove_file(&stop_request_path);
    let opened = Database::open(database_path)?;
    if opened.needs_rebuild {
        rebuild_derived_tables(&opened.database)?;
    }
    let mut farm = Farm {
        database: &opened.database,
        database_path,
        watch: TranscriptWatch::default(),
        lengths_read: HashMap::new(),
        recent_files: VecDeque::new(),
        waiting: HashMap::new(),
        agent_runs_stale: true,
        last_full_scan: None,
        last_agent_run_update: None,
        last_status_write: None,
        last_failure: None,
    };
    farm.reload_from_database()?;
    while !stop_request_path.exists() {
        farm.poll()?;
        let polled_at = Instant::now();
        while polled_at.elapsed() < POLL_INTERVAL && !stop_request_path.exists() {
            thread::sleep(STOP_CHECK_INTERVAL);
        }
    }
    Ok(())
}

pub fn ingest_transcript(database_path: &Path, transcript: &Path) -> Result<(), String> {
    let transcript = &fs::canonicalize(transcript)
        .map_err(|error| format!("{} cannot be read: {error}", transcript.display()))?;
    let started = Instant::now();
    loop {
        if let Some(_lock) = WriteLock::take(database_path)? {
            let opened = Database::open(database_path)?;
            if opened.needs_rebuild {
                rebuild_derived_tables(&opened.database)?;
            }
            read_new_transcript_lines(&opened.database, &[transcript.to_owned()])?;
            return Ok(());
        }
        if is_fully_ingested(database_path, transcript).unwrap_or(false) {
            return Ok(());
        }
        if started.elapsed() >= FARM_WAIT_TIMEOUT {
            return Err(format!(
                "the farm has not read {} yet; `reeve status` shows the folders it watches",
                transcript.display()
            ));
        }
        thread::sleep(FARM_WAIT_POLL_INTERVAL);
    }
}

fn is_fully_ingested(database_path: &Path, transcript: &Path) -> Result<bool, String> {
    let length = fs::metadata(transcript)
        .map_err(|error| format!("{} cannot be measured: {error}", transcript.display()))?
        .len();
    let bytes_read = Database::open(database_path)?
        .database
        .bytes_read_for(&transcript.display().to_string())?;
    Ok(bytes_read.is_some_and(|bytes_read| bytes_read >= length))
}

struct Farm<'farm> {
    database: &'farm Database,
    database_path: &'farm Path,
    watch: TranscriptWatch,
    lengths_read: HashMap<PathBuf, u64>,
    recent_files: VecDeque<PathBuf>,
    waiting: HashMap<String, QueuedAttribution>,
    agent_runs_stale: bool,
    last_full_scan: Option<Instant>,
    last_agent_run_update: Option<Instant>,
    last_status_write: Option<Instant>,
    last_failure: Option<Instant>,
}

impl Farm<'_> {
    fn reload_from_database(&mut self) -> Result<(), String> {
        self.lengths_read = self
            .database
            .bytes_read_by_path()?
            .into_iter()
            .map(|(path, bytes_read)| (PathBuf::from(path), bytes_read))
            .collect();
        self.last_full_scan = None;
        let now = Instant::now();
        for agent in self.database.pending_attributions()? {
            self.queue_attribution(agent, now);
        }
        Ok(())
    }

    fn poll(&mut self) -> Result<(), String> {
        if self
            .last_failure
            .is_some_and(|failure| failure.elapsed() >= RETRY_DELAY)
        {
            self.reload_from_database()?;
            self.agent_runs_stale = true;
            self.last_failure = None;
        }
        let mut run = ParseRun::default();
        let grown_files = self.find_grown_files(&mut run)?;
        if !grown_files.is_empty() {
            let agents = ingest_new_lines(self.database, &grown_files, &mut run)?;
            let now = Instant::now();
            for agent in agents {
                self.queue_attribution(agent, now);
            }
            self.agent_runs_stale = true;
        }
        self.update_agent_runs_when_due(&mut run);
        self.run_due_attribution(&mut run);
        if run.files_that_failed > 0 {
            self.last_failure = Some(Instant::now());
        }
        self.write_status_file();
        Ok(())
    }

    fn queue_attribution(&mut self, agent: PendingAttribution, now: Instant) {
        self.waiting
            .entry(agent.agent_id)
            .and_modify(|waiting| waiting.last_growth = now)
            .or_insert(QueuedAttribution {
                session_id: agent.session_id,
                since: now,
                last_growth: now,
            });
    }

    fn find_grown_files(&mut self, run: &mut ParseRun) -> Result<Vec<TranscriptFile>, String> {
        let folders: Vec<PathBuf> = claude_folders(self.database)?
            .into_iter()
            .map(|folder| folder.transcripts_folder)
            .filter(|folder| folder.is_dir())
            .collect();
        let changes = self.watch.changes_in(&folders);
        let needs_full_scan = changes.some_may_be_missing
            || self
                .last_full_scan
                .is_none_or(|last_scan| last_scan.elapsed() >= FULL_SCAN_INTERVAL);
        if needs_full_scan {
            read_every_run_file(self.database, run);
            self.agent_runs_stale = true;
            self.last_full_scan = Some(Instant::now());
            let every_file = transcript_files_under(&folders)?;
            self.recent_files = most_recent_files(&every_file);
            return Ok(self.filter_grown_files(every_file));
        }
        let files_to_check: BTreeMap<PathBuf, TranscriptFile> = changes
            .paths
            .iter()
            .chain(&self.recent_files)
            .flat_map(|path| transcript_files_at(path))
            .map(|transcript_file| (transcript_file.path.clone(), transcript_file))
            .collect();
        let grown_files = self.filter_grown_files(files_to_check.into_values().collect());
        for grown_file in &grown_files {
            self.recent_files.retain(|path| *path != grown_file.path);
            self.recent_files.push_front(grown_file.path.clone());
        }
        self.recent_files.truncate(MAX_RECENT_FILES);
        Ok(grown_files)
    }

    fn filter_grown_files(&mut self, transcript_files: Vec<TranscriptFile>) -> Vec<TranscriptFile> {
        transcript_files
            .into_iter()
            .filter(|transcript_file| {
                fs::metadata(&transcript_file.path).is_ok_and(|metadata| {
                    self.lengths_read
                        .insert(transcript_file.path.clone(), metadata.len())
                        != Some(metadata.len())
                })
            })
            .collect()
    }

    fn update_agent_runs_when_due(&mut self, run: &mut ParseRun) {
        let is_due = self
            .last_agent_run_update
            .is_none_or(|last_update| last_update.elapsed() >= AGENT_RUN_UPDATE_INTERVAL);
        if self.agent_runs_stale && is_due {
            update_launches_and_agent_runs(self.database, run);
            self.agent_runs_stale = false;
            self.last_agent_run_update = Some(Instant::now());
        }
    }

    fn run_due_attribution(&mut self, run: &mut ParseRun) {
        let (due, still_waiting) =
            std::mem::take(&mut self.waiting)
                .into_iter()
                .partition(|(_, waiting)| {
                    waiting.last_growth.elapsed() >= ATTRIBUTION_DEBOUNCE
                        || waiting.since.elapsed() >= ATTRIBUTION_MAX_DELAY
                });
        self.waiting = still_waiting;
        let agents = due
            .into_iter()
            .map(|(agent_id, waiting)| PendingAttribution {
                session_id: waiting.session_id,
                agent_id,
            })
            .collect();
        attribute_agents(self.database, agents, run);
    }

    fn write_status_file(&mut self) {
        if self
            .last_status_write
            .is_some_and(|note| note.elapsed() < STATUS_WRITE_INTERVAL)
        {
            return;
        }
        let note = FarmStatusFile {
            process_id: std::process::id(),
            last_poll_ms: milliseconds_since_1970(),
        };
        if let Ok(note) = serde_json::to_vec(&note) {
            let _ = fs::write(
                database_sibling_path(self.database_path, FARM_STATUS_FILE_SUFFIX),
                note,
            );
        }
        self.last_status_write = Some(Instant::now());
    }
}

fn most_recent_files(transcript_files: &[TranscriptFile]) -> VecDeque<PathBuf> {
    let mut paths_by_age: Vec<(Reverse<SystemTime>, &PathBuf)> = transcript_files
        .iter()
        .filter_map(|transcript_file| {
            let changed_at = fs::metadata(&transcript_file.path).ok()?.modified().ok()?;
            Some((Reverse(changed_at), &transcript_file.path))
        })
        .collect();
    paths_by_age.sort_unstable();
    paths_by_age
        .into_iter()
        .take(MAX_RECENT_FILES)
        .map(|(_, path)| path.clone())
        .collect()
}

pub fn farm_status(database_path: &Path) -> Result<FarmStatus, String> {
    let is_running = WriteLock::take(database_path)?.is_none();
    let last_poll_ms = fs::read(database_sibling_path(
        database_path,
        FARM_STATUS_FILE_SUFFIX,
    ))
    .ok()
    .and_then(|note| serde_json::from_slice::<FarmStatusFile>(&note).ok())
    .map(|note| note.last_poll_ms);
    let mut folders = Vec::new();
    if database_path.exists() {
        let database = Database::open(database_path)?.database;
        let bytes_read = database.bytes_read_by_path()?;
        for folder in claude_folders(&database)? {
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
        is_installed: is_installed(&background_job(database_path)?),
        is_running,
        last_poll_ms,
        folders,
    })
}

pub fn milliseconds_since_1970() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}
