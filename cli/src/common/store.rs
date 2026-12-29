use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};

use crate::common::transcript_files::TranscriptFile;
use crate::common::what_changed::{INDEXES_BY_PLACE, WHAT_CHANGED_SCHEMA, WHAT_CHANGED_TRIGGERS};
use crate::sys::keep_to_the_owner;

const STORE_SCHEMA_VERSION: i64 = 7;

const FIRST_SCHEMA_VERSION_THAT_KEEPS_EVERY_LINE: i64 = 6;

const MOST_MS_TO_WAIT_FOR_ANOTHER_WRITER: u64 = 30_000;

const WRITER_CACHE_KILOBYTES: i64 = 128 * 1024;

const LOG_PAGES_BETWEEN_CHECKPOINTS: i64 = 1_000;
const LOG_PAGES_BETWEEN_CHECKPOINTS_WHILE_MAKING_TABLES: i64 = 50_000;

const TABLES_THAT_CANNOT_BE_READ_AGAIN: [&str; 5] = [
    "squire_run",
    "charkol_run_file",
    "charkol_task_turn",
    "charkol_task_finish",
    "charkol_task_change",
];

const TABLES_KEPT_WHEN_THE_REST_IS_MADE_AGAIN: [&str; 6] = [
    "claude_folder",
    "transcript_file",
    "line_dictionary",
    "line_part",
    "record",
    "transcript_line",
];

const KEPT_LINES_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS claude_folder (
    claude_folder_id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    transcripts_folder TEXT NOT NULL UNIQUE,
    is_watched INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS transcript_file (
    transcript_file_id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    claude_folder_id INTEGER,
    project_folder TEXT NOT NULL,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    is_main_thread INTEGER NOT NULL,
    bytes_read INTEGER NOT NULL DEFAULT 0,
    lines_read INTEGER NOT NULL DEFAULT 0,
    unparseable_lines INTEGER NOT NULL DEFAULT 0,
    harness_version TEXT
);
CREATE INDEX IF NOT EXISTS transcript_file_by_agent ON transcript_file (agent_id);
CREATE TABLE IF NOT EXISTS line_dictionary (
    dictionary_id INTEGER PRIMARY KEY,
    piece_kind TEXT NOT NULL,
    dictionary BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS line_part (
    part_id INTEGER PRIMARY KEY,
    digest BLOB NOT NULL UNIQUE,
    packed BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS record (
    record_id INTEGER PRIMARY KEY,
    digest BLOB NOT NULL UNIQUE,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    record_type TEXT,
    at_ms INTEGER,
    packed_skeleton BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS transcript_line (
    transcript_file_id INTEGER NOT NULL,
    byte_offset INTEGER NOT NULL,
    record_id INTEGER NOT NULL,
    PRIMARY KEY (transcript_file_id, byte_offset)
) WITHOUT ROWID;
";

const CONVERSATION_SCHEMA: &str = "
CREATE TABLE message (
    message_row_id INTEGER PRIMARY KEY,
    record_id INTEGER NOT NULL,
    position INTEGER NOT NULL,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    author TEXT NOT NULL,
    kind TEXT NOT NULL,
    was_sent_while_busy INTEGER NOT NULL,
    api_message_id TEXT,
    text TEXT NOT NULL
);
CREATE INDEX message_by_agent ON message (agent_id, at_ms);
CREATE INDEX message_by_session ON message (session_id, at_ms);
CREATE INDEX message_by_author ON message (author, at_ms);
CREATE VIRTUAL TABLE message_search USING fts5 (text, content = 'message', content_rowid = 'message_row_id');
CREATE TABLE file_change (
    tool_call_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    path TEXT NOT NULL,
    lines_added INTEGER NOT NULL,
    lines_removed INTEGER NOT NULL,
    hunks TEXT,
    PRIMARY KEY (tool_call_id, position)
);
CREATE INDEX file_change_by_agent ON file_change (agent_id, at_ms);
CREATE INDEX file_change_by_path ON file_change (path, at_ms);
CREATE TABLE git_action (
    tool_call_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    action TEXT NOT NULL,
    branch TEXT,
    reference TEXT,
    commit_sha TEXT,
    pull_request INTEGER,
    url TEXT,
    PRIMARY KEY (tool_call_id, position)
);
CREATE INDEX git_action_by_agent ON git_action (agent_id, at_ms);
CREATE TABLE ticket_action (
    tool_call_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    action TEXT NOT NULL,
    repository TEXT,
    ticket_number INTEGER,
    PRIMARY KEY (tool_call_id, position)
);
CREATE INDEX ticket_action_by_ticket ON ticket_action (ticket_number, at_ms);
CREATE INDEX ticket_action_by_agent ON ticket_action (agent_id, at_ms);
CREATE TABLE agent_run (
    agent_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    launched_by TEXT,
    main_session TEXT NOT NULL,
    was_launched INTEGER NOT NULL,
    kind TEXT,
    title TEXT,
    folders TEXT,
    first_ms INTEGER,
    last_ms INTEGER,
    active_minutes INTEGER
);
CREATE INDEX agent_run_by_main_session ON agent_run (main_session);
";

const TABLES_ADDED_WITHOUT_A_NEW_SCHEMA_VERSION: &str = "
CREATE TABLE IF NOT EXISTS agent_launch (
    tool_call_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    launcher TEXT NOT NULL,
    kind TEXT,
    description TEXT,
    continues_an_agent INTEGER NOT NULL,
    launched_ms INTEGER NOT NULL,
    launched_session_id TEXT
);
CREATE INDEX IF NOT EXISTS agent_launch_by_launched_session ON agent_launch (launched_session_id);
CREATE INDEX IF NOT EXISTS agent_launch_by_session ON agent_launch (session_id);
CREATE TABLE IF NOT EXISTS squire_run (
    session_id TEXT PRIMARY KEY,
    kind TEXT,
    description TEXT
);
CREATE TABLE IF NOT EXISTS charkol_run_file (
    run TEXT PRIMARY KEY,
    bytes_read INTEGER NOT NULL DEFAULT 0,
    lines_read INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS charkol_task_turn (
    run TEXT NOT NULL,
    line_number INTEGER NOT NULL,
    task_id INTEGER NOT NULL,
    agent TEXT,
    provider TEXT,
    side TEXT,
    claude_session TEXT,
    sent_ms INTEGER,
    ended_ms INTEGER,
    reached INTEGER NOT NULL,
    compactions INTEGER,
    PRIMARY KEY (run, line_number)
);
CREATE INDEX IF NOT EXISTS charkol_task_turn_by_task ON charkol_task_turn (task_id);
CREATE INDEX IF NOT EXISTS charkol_task_turn_by_session ON charkol_task_turn (claude_session, sent_ms);
CREATE TABLE IF NOT EXISTS charkol_task_finish (
    run TEXT NOT NULL,
    line_number INTEGER NOT NULL,
    task_id INTEGER NOT NULL,
    agent TEXT,
    agent_id TEXT,
    status TEXT NOT NULL,
    failed_because TEXT,
    at_ms INTEGER NOT NULL,
    PRIMARY KEY (run, line_number)
);
CREATE INDEX IF NOT EXISTS charkol_task_finish_by_task ON charkol_task_finish (task_id, at_ms);
CREATE TABLE IF NOT EXISTS charkol_task_change (
    run TEXT NOT NULL,
    line_number INTEGER NOT NULL,
    task_id INTEGER NOT NULL,
    kind TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    PRIMARY KEY (run, line_number)
);
CREATE INDEX IF NOT EXISTS charkol_task_change_by_task ON charkol_task_change (task_id, at_ms);
CREATE INDEX IF NOT EXISTS tool_call_by_message ON tool_call (message_id);
CREATE VIEW IF NOT EXISTS charkol_task_request AS
SELECT charkol_task_turn.run, charkol_task_turn.line_number, charkol_task_turn.task_id,
       charkol_task_turn.side, charkol_task_turn.sent_ms, charkol_task_turn.reached, request.*
FROM charkol_task_turn
JOIN request ON request.session_id = charkol_task_turn.claude_session
 AND request.first_entry_ms BETWEEN charkol_task_turn.sent_ms AND charkol_task_turn.ended_ms;
CREATE VIEW IF NOT EXISTS charkol_task_tool_call AS
SELECT charkol_task_request.run, charkol_task_request.line_number, charkol_task_request.task_id,
       charkol_task_request.side, charkol_task_request.sent_ms, charkol_task_request.reached, tool_call.*
FROM charkol_task_request
JOIN tool_call ON tool_call.message_id = charkol_task_request.message_id;
";

const STORE_SCHEMA: &str = "
CREATE TABLE session (
    session_id TEXT PRIMARY KEY,
    project_folder TEXT NOT NULL,
    custom_title TEXT,
    generated_title TEXT,
    working_directory TEXT,
    first_record_ms INTEGER,
    last_record_ms INTEGER,
    harness_cost_usd REAL,
    harness_total_duration_ms INTEGER,
    harness_model_duration_ms INTEGER,
    harness_tool_duration_ms INTEGER,
    was_typed_into INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE agent (
    agent_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    is_main_thread INTEGER NOT NULL,
    agent_type TEXT,
    description TEXT,
    requested_model TEXT,
    effort TEXT,
    spawn_depth INTEGER,
    started_by_tool_call_id TEXT,
    first_record_ms INTEGER,
    last_record_ms INTEGER
);
CREATE TABLE request_attempt (
    request_ref TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    started_ms INTEGER NOT NULL,
    model TEXT
);
CREATE TABLE request (
    message_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    request_ref TEXT,
    api_request_id TEXT,
    model TEXT,
    first_entry_ms INTEGER NOT NULL,
    last_entry_ms INTEGER NOT NULL,
    input_tokens INTEGER NOT NULL,
    output_tokens INTEGER NOT NULL,
    cache_write_tokens INTEGER NOT NULL,
    cache_write_5m_tokens INTEGER NOT NULL,
    cache_write_1h_tokens INTEGER NOT NULL,
    cache_read_tokens INTEGER NOT NULL,
    thinking_tokens INTEGER NOT NULL,
    text_json_bytes INTEGER NOT NULL,
    thinking_json_bytes INTEGER NOT NULL,
    stop_reason TEXT,
    transcript_file_id INTEGER NOT NULL,
    first_entry_byte_offset INTEGER NOT NULL
);
CREATE TABLE tool_call (
    tool_call_id TEXT PRIMARY KEY,
    message_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    tool_name TEXT NOT NULL,
    called_ms INTEGER NOT NULL,
    returned_ms INTEGER,
    input TEXT,
    call_record_id INTEGER NOT NULL,
    result_record_id INTEGER,
    input_json_bytes INTEGER NOT NULL,
    result_json_bytes INTEGER,
    result_text_bytes INTEGER,
    result_image_count INTEGER,
    result_image_tokens INTEGER,
    is_error INTEGER,
    transcript_file_id INTEGER NOT NULL,
    call_byte_offset INTEGER NOT NULL,
    result_byte_offset INTEGER,
    result_read_by_message_id TEXT
);
CREATE TABLE bash_program (
    tool_call_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    session_id TEXT NOT NULL,
    program TEXT NOT NULL,
    subcommand TEXT,
    PRIMARY KEY (tool_call_id, position)
);
CREATE TABLE file_touch (
    tool_call_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    path TEXT NOT NULL,
    was_changed INTEGER NOT NULL,
    PRIMARY KEY (tool_call_id, position)
);
CREATE TABLE prompt (
    record_uuid TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    sent_ms INTEGER NOT NULL,
    is_meta INTEGER NOT NULL,
    is_compact_summary INTEGER NOT NULL,
    content_json_bytes INTEGER NOT NULL,
    transcript_file_id INTEGER NOT NULL,
    byte_offset INTEGER NOT NULL
);
CREATE TABLE compaction (
    record_uuid TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    trigger_kind TEXT,
    tokens_before INTEGER,
    tokens_after INTEGER,
    duration_ms INTEGER,
    transcript_file_id INTEGER NOT NULL,
    byte_offset INTEGER NOT NULL
);
CREATE TABLE attachment (
    record_uuid TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    attachment_kind TEXT NOT NULL,
    rendered_role TEXT,
    rendered_json_bytes INTEGER NOT NULL,
    transcript_file_id INTEGER NOT NULL,
    byte_offset INTEGER NOT NULL
);
CREATE TABLE context_piece (
    context_piece_id INTEGER PRIMARY KEY,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    detail TEXT,
    tool_call_id TEXT,
    tool_name TEXT,
    entered_with_message_id TEXT,
    context_number INTEGER NOT NULL,
    entered_tokens REAL NOT NULL,
    output_tokens REAL NOT NULL,
    carried_tokens REAL NOT NULL,
    requests_carried INTEGER NOT NULL
);
CREATE TABLE context_piece_spend (
    context_piece_id INTEGER NOT NULL,
    agent_id TEXT NOT NULL,
    model TEXT NOT NULL,
    input_tokens REAL NOT NULL,
    cache_write_5m_tokens REAL NOT NULL,
    cache_write_1h_tokens REAL NOT NULL,
    cache_read_tokens REAL NOT NULL,
    PRIMARY KEY (context_piece_id, model)
);
CREATE TABLE attribution_check (
    agent_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    requests INTEGER NOT NULL,
    prompt_tokens REAL NOT NULL,
    attributed_prompt_tokens REAL NOT NULL,
    output_tokens REAL NOT NULL,
    attributed_output_tokens REAL NOT NULL,
    contexts INTEGER NOT NULL,
    shrinks_without_a_compaction INTEGER NOT NULL,
    growths_with_nothing_recorded INTEGER NOT NULL
);
CREATE TABLE result_reread (
    tool_call_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    text_bytes INTEGER NOT NULL,
    line_bytes_still_in_context INTEGER NOT NULL,
    line_bytes_from_an_earlier_context INTEGER NOT NULL,
    line_bytes_another_agent_read INTEGER NOT NULL,
    line_bytes_another_agent_wrote INTEGER NOT NULL,
    passage_bytes_still_in_context INTEGER NOT NULL,
    passage_bytes_from_an_earlier_context INTEGER NOT NULL,
    passage_bytes_another_agent_read INTEGER NOT NULL,
    passage_bytes_another_agent_wrote INTEGER NOT NULL
);
CREATE TABLE record_type_count (
    transcript_file_id INTEGER NOT NULL,
    record_type TEXT NOT NULL,
    handling TEXT NOT NULL,
    record_count INTEGER NOT NULL,
    byte_count INTEGER NOT NULL,
    PRIMARY KEY (transcript_file_id, record_type)
);
CREATE INDEX request_by_agent ON request (agent_id, first_entry_ms);
CREATE INDEX request_by_session ON request (session_id, first_entry_ms);
CREATE INDEX tool_call_by_agent ON tool_call (agent_id, called_ms);
CREATE INDEX tool_call_by_session ON tool_call (session_id, called_ms);
CREATE INDEX agent_by_session ON agent (session_id);
CREATE INDEX context_piece_by_agent ON context_piece (agent_id);
CREATE INDEX context_piece_by_session ON context_piece (session_id, kind);
CREATE INDEX context_piece_spend_by_agent ON context_piece_spend (agent_id);
CREATE INDEX tool_call_by_reader ON tool_call (result_read_by_message_id);
CREATE INDEX bash_program_by_session ON bash_program (session_id);
CREATE INDEX file_touch_by_session ON file_touch (session_id, path);
CREATE INDEX result_reread_by_session ON result_reread (session_id);
CREATE INDEX context_piece_by_tool_call ON context_piece (tool_call_id);
";

const COUNTED_TABLES: [&str; 25] = [
    "record",
    "message",
    "file_change",
    "git_action",
    "ticket_action",
    "agent_run",
    "transcript_file",
    "session",
    "agent",
    "request_attempt",
    "request",
    "tool_call",
    "bash_program",
    "file_touch",
    "prompt",
    "attachment",
    "compaction",
    "context_piece",
    "result_reread",
    "agent_launch",
    "squire_run",
    "charkol_run_file",
    "charkol_task_turn",
    "charkol_task_finish",
    "charkol_task_change",
];

pub struct Store {
    connection: Connection,
}

pub struct OpenedStore {
    pub store: Store,
    pub must_make_its_tables_again: bool,
    pub older_store_set_aside: Option<PathBuf>,
}

pub struct TranscriptFileCheckpoint {
    pub transcript_file_id: i64,
    pub bytes_read: u64,
}

pub struct AgentRow<'row> {
    pub agent_id: &'row str,
    pub session_id: &'row str,
    pub is_main_thread: bool,
    pub agent_type: Option<&'row str>,
    pub description: Option<&'row str>,
    pub requested_model: Option<&'row str>,
    pub effort: Option<&'row str>,
    pub spawn_depth: Option<i64>,
    pub started_by_tool_call_id: Option<&'row str>,
}

pub struct RequestAttemptRow<'row> {
    pub request_ref: &'row str,
    pub session_id: &'row str,
    pub agent_id: &'row str,
    pub started_ms: i64,
    pub model: Option<&'row str>,
}

pub struct RequestEntryRow<'row> {
    pub message_id: &'row str,
    pub session_id: &'row str,
    pub agent_id: &'row str,
    pub request_ref: Option<&'row str>,
    pub api_request_id: Option<&'row str>,
    pub model: Option<&'row str>,
    pub entry_ms: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_write_tokens: i64,
    pub cache_write_5m_tokens: i64,
    pub cache_write_1h_tokens: i64,
    pub cache_read_tokens: i64,
    pub thinking_tokens: i64,
    pub text_json_bytes: usize,
    pub thinking_json_bytes: usize,
    pub stop_reason: Option<&'row str>,
    pub transcript_file_id: i64,
    pub entry_byte_offset: u64,
}

pub struct ToolCallRow<'row> {
    pub tool_call_id: &'row str,
    pub message_id: &'row str,
    pub session_id: &'row str,
    pub agent_id: &'row str,
    pub tool_name: &'row str,
    pub called_ms: i64,
    pub input: Option<&'row str>,
    pub call_record_id: i64,
    pub input_json_bytes: usize,
    pub transcript_file_id: i64,
    pub call_byte_offset: u64,
}

pub struct BashProgramRow<'row> {
    pub tool_call_id: &'row str,
    pub position: usize,
    pub session_id: &'row str,
    pub program: &'row str,
    pub subcommand: Option<&'row str>,
}

pub struct FileTouchRow<'row> {
    pub tool_call_id: &'row str,
    pub position: usize,
    pub session_id: &'row str,
    pub agent_id: &'row str,
    pub path: &'row str,
    pub was_changed: bool,
}

pub struct ToolResultRow<'row> {
    pub tool_call_id: &'row str,
    pub returned_ms: i64,
    pub result_json_bytes: usize,
    pub result_text_bytes: usize,
    pub result_image_count: usize,
    pub result_image_tokens: Option<i64>,
    pub is_error: bool,
    pub result_byte_offset: u64,
    pub result_record_id: i64,
}

pub struct CalledTool {
    pub tool_name: String,
    pub session_id: String,
    pub agent_id: String,
    pub called_ms: i64,
    pub call_record_id: i64,
}

pub struct AgentLaunchRow<'row> {
    pub tool_call_id: &'row str,
    pub session_id: &'row str,
    pub agent_id: &'row str,
    pub launcher: &'row str,
    pub kind: Option<&'row str>,
    pub description: Option<&'row str>,
    pub continues_an_agent: bool,
    pub launched_ms: i64,
}

pub struct SquireRunRow<'row> {
    pub session_id: &'row str,
    pub kind: Option<&'row str>,
    pub description: Option<&'row str>,
}

pub struct CharkolRunFileProgress {
    pub bytes_read: u64,
    pub lines_read: u64,
}

pub struct CharkolLineKey<'row> {
    pub run: &'row str,
    pub line_number: u64,
}

pub struct CharkolTaskTurnRow<'row> {
    pub task_id: i64,
    pub agent: Option<&'row str>,
    pub provider: Option<&'row str>,
    pub side: Option<&'row str>,
    pub claude_session: Option<&'row str>,
    pub sent_ms: Option<i64>,
    pub ended_ms: Option<i64>,
    pub reached: bool,
    pub compactions: Option<i64>,
}

pub struct CharkolTaskFinishRow<'row> {
    pub task_id: i64,
    pub agent: Option<&'row str>,
    pub agent_id: Option<&'row str>,
    pub status: &'row str,
    pub failed_because: Option<&'row str>,
    pub at_ms: i64,
}

pub struct CharkolTaskChangeRow<'row> {
    pub task_id: i64,
    pub kind: &'row str,
    pub at_ms: i64,
}

pub struct AwaitingAccounting {
    pub session_id: String,
    pub agent_id: String,
}

pub struct UnlinkedLaunch {
    pub tool_call_id: String,
    pub kind: Option<String>,
    pub description: Option<String>,
    pub launched_ms: i64,
}

pub struct PromptRow<'row> {
    pub record_uuid: &'row str,
    pub session_id: &'row str,
    pub agent_id: &'row str,
    pub sent_ms: i64,
    pub is_meta: bool,
    pub is_compact_summary: bool,
    pub content_json_bytes: usize,
    pub transcript_file_id: i64,
    pub byte_offset: u64,
}

pub struct CompactionRow<'row> {
    pub record_uuid: &'row str,
    pub session_id: &'row str,
    pub agent_id: &'row str,
    pub at_ms: i64,
    pub trigger_kind: Option<&'row str>,
    pub tokens_before: Option<i64>,
    pub tokens_after: Option<i64>,
    pub duration_ms: Option<i64>,
    pub transcript_file_id: i64,
    pub byte_offset: u64,
}

pub struct AttachmentRow<'row> {
    pub record_uuid: &'row str,
    pub session_id: &'row str,
    pub agent_id: &'row str,
    pub at_ms: i64,
    pub attachment_kind: &'row str,
    pub rendered_role: Option<&'row str>,
    pub rendered_json_bytes: usize,
    pub transcript_file_id: i64,
    pub byte_offset: u64,
}

#[derive(Default)]
pub struct SessionFacts {
    pub custom_title: Option<String>,
    pub generated_title: Option<String>,
    pub working_directory: Option<String>,
    pub first_record_ms: Option<i64>,
    pub last_record_ms: Option<i64>,
    pub harness_cost_usd: Option<f64>,
    pub harness_total_duration_ms: Option<i64>,
    pub harness_model_duration_ms: Option<i64>,
    pub harness_tool_duration_ms: Option<i64>,
    pub was_typed_into: bool,
}

pub struct TranscriptFileProgress<'row> {
    pub transcript_file_id: i64,
    pub bytes_read: u64,
    pub lines_added: u64,
    pub unparseable_lines_added: u64,
    pub harness_version: Option<&'row str>,
}

fn sqlite_integer(count: impl TryInto<i64>) -> i64 {
    count.try_into().unwrap_or(i64::MAX)
}

trait StoreStep<T> {
    fn or_say(self, what_the_store_was_doing: &str) -> Result<T, String>;
}

impl<T> StoreStep<T> for rusqlite::Result<T> {
    fn or_say(self, what_the_store_was_doing: &str) -> Result<T, String> {
        self.map_err(|error| format!("the store failed while {what_the_store_was_doing}: {error}"))
    }
}

impl Store {
    pub fn open(store_path: &Path) -> Result<OpenedStore, String> {
        if let Some(store_folder) = store_path.parent() {
            fs::create_dir_all(store_folder).map_err(|error| {
                format!("{} cannot be created: {error}", store_folder.display())
            })?;
        }
        let mut connection = Self::connect(store_path)?;
        let schema_version = Self::schema_version(&connection)?;
        if schema_version > STORE_SCHEMA_VERSION {
            return Err(format!(
                "{} holds store layout {schema_version}, newer than this reeve's {STORE_SCHEMA_VERSION}, so it is left as it is; open it with a newer reeve or name another store",
                store_path.display()
            ));
        }
        let mut older_store_set_aside = None;
        if (1..FIRST_SCHEMA_VERSION_THAT_KEEPS_EVERY_LINE).contains(&schema_version) {
            let set_aside = Self::set_aside(connection, store_path, schema_version)?;
            connection = Self::connect(store_path)?;
            older_store_set_aside = Some(set_aside);
        }
        let store = Store { connection };
        let must_make_its_tables_again = older_store_set_aside.is_none()
            && schema_version != 0
            && schema_version < STORE_SCHEMA_VERSION;
        if Self::schema_version(&store.connection)? == 0 {
            store.begin()?;
            let created = store
                .connection
                .execute_batch(KEPT_LINES_SCHEMA)
                .and_then(|()| store.create_the_tables_made_from_lines())
                .or_say("creating its tables")
                .and_then(|()| store.note_that_its_tables_are_made());
            if let Err(failure) = created {
                store.roll_back();
                return Err(failure);
            }
            store.commit()?;
        }
        if let Some(older_store) = &older_store_set_aside {
            store.copy_what_cannot_be_read_again(older_store)?;
        }
        Ok(OpenedStore {
            store,
            must_make_its_tables_again,
            older_store_set_aside,
        })
    }

    fn create_the_tables_made_from_lines(&self) -> rusqlite::Result<()> {
        self.connection.execute_batch(STORE_SCHEMA)?;
        self.connection.execute_batch(CONVERSATION_SCHEMA)?;
        self.connection
            .execute_batch(TABLES_ADDED_WITHOUT_A_NEW_SCHEMA_VERSION)?;
        self.connection.execute_batch(WHAT_CHANGED_SCHEMA)?;
        self.connection.execute_batch(WHAT_CHANGED_TRIGGERS)
    }

    fn set_aside(
        connection: Connection,
        store_path: &Path,
        schema_version: i64,
    ) -> Result<PathBuf, String> {
        connection
            .execute_batch("PRAGMA journal_mode = DELETE;")
            .or_say("setting an older store aside")?;
        drop(connection);
        let mut name = store_path.as_os_str().to_owned();
        name.push(format!(".layout-{schema_version}"));
        let set_aside = PathBuf::from(name);
        if set_aside.exists() {
            return Err(format!(
                "{} holds an older layout and {} already exists, so nothing was moved",
                store_path.display(),
                set_aside.display()
            ));
        }
        fs::rename(store_path, &set_aside)
            .map_err(|error| format!("{} cannot be set aside: {error}", store_path.display()))?;
        Ok(set_aside)
    }

    fn copy_what_cannot_be_read_again(&self, older_store: &Path) -> Result<(), String> {
        self.connection
            .execute(
                "ATTACH DATABASE ?1 AS older",
                params![older_store.display().to_string()],
            )
            .or_say("opening the older store")?;
        for table in TABLES_THAT_CANNOT_BE_READ_AGAIN {
            let older_store_has_it: bool = self
                .connection
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM older.sqlite_master WHERE type = 'table' AND name = ?1)",
                    params![table],
                    |row| row.get(0),
                )
                .or_say("reading the older store")?;
            if older_store_has_it {
                self.connection
                    .execute_batch(&format!(
                        "INSERT OR IGNORE INTO main.{table} SELECT * FROM older.{table}"
                    ))
                    .or_say("copying from the older store")?;
            }
        }
        self.connection
            .execute_batch("DETACH DATABASE older")
            .or_say("closing the older store")
    }

    pub fn clear_the_tables_made_from_lines(&self) -> Result<(), String> {
        let made_from_lines: Vec<String> = self
            .connection
            .prepare(
                "SELECT name FROM sqlite_master
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'message_search_%'
                 ORDER BY name = 'message_search' DESC",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()
            })
            .or_say("listing its tables")?
            .into_iter()
            .filter(|table| {
                !TABLES_KEPT_WHEN_THE_REST_IS_MADE_AGAIN.contains(&table.as_str())
                    && !TABLES_THAT_CANNOT_BE_READ_AGAIN.contains(&table.as_str())
            })
            .collect();
        self.connection
            .execute_batch("DROP VIEW IF EXISTS charkol_task_tool_call; DROP VIEW IF EXISTS charkol_task_request;")
            .or_say("clearing its views")?;
        for table in made_from_lines {
            self.connection
                .execute_batch(&format!("DROP TABLE {table}"))
                .or_say("clearing a table")?;
        }
        self.create_the_tables_made_from_lines()
            .or_say("creating its tables again")
    }

    fn connect(store_path: &Path) -> Result<Connection, String> {
        keep_to_the_owner(store_path).map_err(|error| {
            format!(
                "{} cannot be kept to its owner: {error}",
                store_path.display()
            )
        })?;
        let connection = Connection::open(store_path)
            .map_err(|error| format!("{} cannot be opened: {error}", store_path.display()))?;
        connection
            .busy_timeout(Duration::from_millis(MOST_MS_TO_WAIT_FOR_ANOTHER_WRITER))
            .and_then(|()| {
                connection.execute_batch(&format!(
                    "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA cache_size = -{WRITER_CACHE_KILOBYTES};"
                ))
            })
            .or_say("setting its journal mode")?;
        Ok(connection)
    }

    fn schema_version(connection: &Connection) -> Result<i64, String> {
        connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .or_say("reading its schema version")
    }

    pub fn begin(&self) -> Result<(), String> {
        self.connection
            .execute_batch("BEGIN IMMEDIATE")
            .or_say("starting a transaction")
    }

    pub fn commit(&self) -> Result<(), String> {
        self.connection
            .execute_batch("COMMIT")
            .or_say("committing a transaction")
    }

    pub fn roll_back(&self) {
        let _ = self.connection.execute_batch("ROLLBACK");
    }

    pub fn transcript_file_checkpoint(
        &self,
        path: &str,
        transcript_file: &TranscriptFile,
        claude_folder_id: Option<i64>,
    ) -> Result<TranscriptFileCheckpoint, String> {
        self.connection
            .prepare_cached(
                "INSERT INTO transcript_file (path, claude_folder_id, project_folder, session_id, agent_id, is_main_thread)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(path) DO UPDATE SET claude_folder_id = excluded.claude_folder_id",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    path,
                    claude_folder_id,
                    transcript_file.project_folder,
                    transcript_file.session_id,
                    transcript_file.agent_id,
                    transcript_file.is_main_thread
                ])
            })
            .or_say("registering a transcript file")?;
        self.connection
            .prepare_cached(
                "SELECT transcript_file_id, bytes_read FROM transcript_file WHERE path = ?1",
            )
            .and_then(|mut statement| {
                statement.query_row(params![path], |row| {
                    let bytes_read: i64 = row.get(1)?;
                    Ok(TranscriptFileCheckpoint {
                        transcript_file_id: row.get(0)?,
                        bytes_read: bytes_read.unsigned_abs(),
                    })
                })
            })
            .or_say("reading how far a transcript file was read")
    }

    pub fn forget_transcript_file_progress(&self, transcript_file_id: i64) -> Result<(), String> {
        self.connection
            .execute(
                "UPDATE transcript_file SET bytes_read = 0, lines_read = 0, unparseable_lines = 0 WHERE transcript_file_id = ?1",
                params![transcript_file_id],
            )
            .or_say("resetting how far a transcript file was read")?;
        self.connection
            .execute(
                "DELETE FROM record_type_count WHERE transcript_file_id = ?1",
                params![transcript_file_id],
            )
            .or_say("clearing a transcript file's record counts")?;
        self.connection
            .execute(
                "DELETE FROM transcript_line WHERE transcript_file_id = ?1",
                params![transcript_file_id],
            )
            .or_say("clearing which lines a transcript file held")?;
        Ok(())
    }

    pub fn bytes_read_by_path(&self) -> Result<HashMap<String, u64>, String> {
        self.connection
            .prepare_cached("SELECT path, bytes_read FROM transcript_file")
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| {
                        Ok((row.get(0)?, row.get::<_, i64>(1)?.unsigned_abs()))
                    })?
                    .collect()
            })
            .or_say("reading how far each transcript was read")
    }

    pub fn records_by_byte_offset(
        &self,
        transcript_file_id: i64,
    ) -> Result<HashMap<u64, i64>, String> {
        self.connection
            .prepare_cached(
                "SELECT byte_offset, record_id FROM transcript_line WHERE transcript_file_id = ?1",
            )
            .and_then(|mut statement| {
                statement
                    .query_map(params![transcript_file_id], |row| {
                        Ok((row.get::<_, i64>(0)?.unsigned_abs(), row.get(1)?))
                    })?
                    .collect()
            })
            .or_say("listing a transcript's lines")
    }

    pub fn kept_transcript_files(&self) -> Result<Vec<(i64, TranscriptFile)>, String> {
        self.connection
            .prepare_cached(
                "SELECT transcript_file_id, path, project_folder, session_id, agent_id, is_main_thread
                 FROM transcript_file ORDER BY transcript_file_id",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| {
                        Ok((
                            row.get(0)?,
                            TranscriptFile {
                                path: PathBuf::from(row.get::<_, String>(1)?),
                                project_folder: row.get(2)?,
                                session_id: row.get(3)?,
                                agent_id: row.get(4)?,
                                is_main_thread: row.get(5)?,
                            },
                        ))
                    })?
                    .collect()
            })
            .or_say("listing the transcripts it keeps")
    }

    pub fn advance_transcript_file(&self, progress: &TranscriptFileProgress) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "UPDATE transcript_file SET bytes_read = ?2, lines_read = lines_read + ?3,
                 unparseable_lines = unparseable_lines + ?4, harness_version = COALESCE(?5, harness_version)
                 WHERE transcript_file_id = ?1",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    progress.transcript_file_id,
                    sqlite_integer(progress.bytes_read),
                    sqlite_integer(progress.lines_added),
                    sqlite_integer(progress.unparseable_lines_added),
                    progress.harness_version
                ])
            })
            .or_say("recording how far a transcript file was read")?;
        Ok(())
    }

    pub fn add_record_type_count(
        &self,
        transcript_file_id: i64,
        record_type: &str,
        handling: &str,
        record_count: u64,
        byte_count: u64,
    ) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT INTO record_type_count (transcript_file_id, record_type, handling, record_count, byte_count)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(transcript_file_id, record_type) DO UPDATE SET
                 handling = excluded.handling,
                 record_count = record_count + excluded.record_count,
                 byte_count = byte_count + excluded.byte_count",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    transcript_file_id,
                    record_type,
                    handling,
                    sqlite_integer(record_count),
                    sqlite_integer(byte_count)
                ])
            })
            .or_say("counting records by type")?;
        Ok(())
    }

    pub fn ensure_session(&self, session_id: &str, project_folder: &str) -> Result<(), String> {
        self.connection
            .prepare_cached("INSERT INTO session (session_id, project_folder) VALUES (?1, ?2) ON CONFLICT(session_id) DO NOTHING")
            .and_then(|mut statement| statement.execute(params![session_id, project_folder]))
            .or_say("registering a session")?;
        Ok(())
    }

    pub fn apply_session_facts(
        &self,
        session_id: &str,
        agent_id: &str,
        facts: &SessionFacts,
    ) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "UPDATE agent SET
                 first_record_ms = CASE WHEN ?2 IS NOT NULL AND (first_record_ms IS NULL OR ?2 < first_record_ms) THEN ?2 ELSE first_record_ms END,
                 last_record_ms = CASE WHEN ?3 IS NOT NULL AND (last_record_ms IS NULL OR ?3 > last_record_ms) THEN ?3 ELSE last_record_ms END
                 WHERE agent_id = ?1",
            )
            .and_then(|mut statement| {
                statement.execute(params![agent_id, facts.first_record_ms, facts.last_record_ms])
            })
            .or_say("recording when an agent worked")?;
        self.connection
            .prepare_cached(
                "UPDATE session SET
                 custom_title = COALESCE(?2, custom_title),
                 generated_title = COALESCE(?3, generated_title),
                 working_directory = COALESCE(working_directory, ?4),
                 first_record_ms = CASE WHEN ?5 IS NOT NULL AND (first_record_ms IS NULL OR ?5 < first_record_ms) THEN ?5 ELSE first_record_ms END,
                 last_record_ms = CASE WHEN ?6 IS NOT NULL AND (last_record_ms IS NULL OR ?6 > last_record_ms) THEN ?6 ELSE last_record_ms END,
                 harness_cost_usd = COALESCE(?7, harness_cost_usd),
                 harness_total_duration_ms = COALESCE(?8, harness_total_duration_ms),
                 harness_model_duration_ms = COALESCE(?9, harness_model_duration_ms),
                 harness_tool_duration_ms = COALESCE(?10, harness_tool_duration_ms),
                 was_typed_into = MAX(was_typed_into, ?11)
                 WHERE session_id = ?1",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    session_id,
                    facts.custom_title,
                    facts.generated_title,
                    facts.working_directory,
                    facts.first_record_ms,
                    facts.last_record_ms,
                    facts.harness_cost_usd,
                    facts.harness_total_duration_ms,
                    facts.harness_model_duration_ms,
                    facts.harness_tool_duration_ms,
                    facts.was_typed_into
                ])
            })
            .or_say("recording what a transcript says about its session")?;
        Ok(())
    }

    pub fn upsert_agent(&self, agent: &AgentRow) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT INTO agent (agent_id, session_id, is_main_thread, agent_type, description, requested_model, effort, spawn_depth, started_by_tool_call_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(agent_id) DO UPDATE SET
                 agent_type = excluded.agent_type,
                 description = excluded.description,
                 requested_model = excluded.requested_model,
                 effort = excluded.effort,
                 spawn_depth = excluded.spawn_depth,
                 started_by_tool_call_id = excluded.started_by_tool_call_id",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    agent.agent_id,
                    agent.session_id,
                    agent.is_main_thread,
                    agent.agent_type,
                    agent.description,
                    agent.requested_model,
                    agent.effort,
                    agent.spawn_depth,
                    agent.started_by_tool_call_id
                ])
            })
            .or_say("recording an agent")?;
        Ok(())
    }

    pub fn insert_request_attempt(&self, attempt: &RequestAttemptRow) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT INTO request_attempt (request_ref, session_id, agent_id, started_ms, model)
                 VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(request_ref) DO NOTHING",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    attempt.request_ref,
                    attempt.session_id,
                    attempt.agent_id,
                    attempt.started_ms,
                    attempt.model
                ])
            })
            .or_say("recording a request attempt")?;
        Ok(())
    }

    pub fn transcript_file_holding_request(&self, message_id: &str) -> Result<Option<i64>, String> {
        self.connection
            .prepare_cached("SELECT transcript_file_id FROM request WHERE message_id = ?1")
            .and_then(|mut statement| {
                statement
                    .query_row(params![message_id], |row| row.get(0))
                    .optional()
            })
            .or_say("looking up which transcript file holds a request")
    }

    pub fn upsert_request_entry(&self, entry: &RequestEntryRow) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT INTO request (message_id, session_id, agent_id, request_ref, api_request_id, model,
                 first_entry_ms, last_entry_ms, input_tokens, output_tokens, cache_write_tokens, cache_read_tokens,
                 stop_reason, transcript_file_id, first_entry_byte_offset,
                 cache_write_5m_tokens, cache_write_1h_tokens, thinking_tokens, text_json_bytes, thinking_json_bytes)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)
                 ON CONFLICT(message_id) DO UPDATE SET
                 cache_write_5m_tokens = MAX(cache_write_5m_tokens, excluded.cache_write_5m_tokens),
                 cache_write_1h_tokens = MAX(cache_write_1h_tokens, excluded.cache_write_1h_tokens),
                 thinking_tokens = MAX(thinking_tokens, excluded.thinking_tokens),
                 text_json_bytes = text_json_bytes + excluded.text_json_bytes,
                 thinking_json_bytes = thinking_json_bytes + excluded.thinking_json_bytes,
                 request_ref = COALESCE(request_ref, excluded.request_ref),
                 api_request_id = COALESCE(api_request_id, excluded.api_request_id),
                 model = COALESCE(model, excluded.model),
                 first_entry_ms = MIN(first_entry_ms, excluded.first_entry_ms),
                 last_entry_ms = MAX(last_entry_ms, excluded.last_entry_ms),
                 input_tokens = MAX(input_tokens, excluded.input_tokens),
                 output_tokens = MAX(output_tokens, excluded.output_tokens),
                 cache_write_tokens = MAX(cache_write_tokens, excluded.cache_write_tokens),
                 cache_read_tokens = MAX(cache_read_tokens, excluded.cache_read_tokens),
                 stop_reason = COALESCE(excluded.stop_reason, stop_reason)",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    entry.message_id,
                    entry.session_id,
                    entry.agent_id,
                    entry.request_ref,
                    entry.api_request_id,
                    entry.model,
                    entry.entry_ms,
                    entry.input_tokens,
                    entry.output_tokens,
                    entry.cache_write_tokens,
                    entry.cache_read_tokens,
                    entry.stop_reason,
                    entry.transcript_file_id,
                    sqlite_integer(entry.entry_byte_offset),
                    entry.cache_write_5m_tokens,
                    entry.cache_write_1h_tokens,
                    entry.thinking_tokens,
                    sqlite_integer(entry.text_json_bytes),
                    sqlite_integer(entry.thinking_json_bytes)
                ])
            })
            .or_say("recording a request")?;
        Ok(())
    }

    pub fn insert_tool_call(&self, tool_call: &ToolCallRow) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT INTO tool_call (tool_call_id, message_id, session_id, agent_id, tool_name, called_ms,
                 input_json_bytes, transcript_file_id, call_byte_offset, input, call_record_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) ON CONFLICT(tool_call_id) DO NOTHING",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    tool_call.tool_call_id,
                    tool_call.message_id,
                    tool_call.session_id,
                    tool_call.agent_id,
                    tool_call.tool_name,
                    tool_call.called_ms,
                    sqlite_integer(tool_call.input_json_bytes),
                    tool_call.transcript_file_id,
                    sqlite_integer(tool_call.call_byte_offset),
                    tool_call.input,
                    tool_call.call_record_id
                ])
            })
            .or_say("recording a tool call")?;
        Ok(())
    }

    pub fn insert_bash_program(&self, bash_program: &BashProgramRow) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT INTO bash_program (tool_call_id, position, session_id, program, subcommand)
                 VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(tool_call_id, position) DO NOTHING",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    bash_program.tool_call_id,
                    sqlite_integer(bash_program.position),
                    bash_program.session_id,
                    bash_program.program,
                    bash_program.subcommand
                ])
            })
            .or_say("recording a program a Bash call ran")?;
        Ok(())
    }

    pub fn insert_file_touch(&self, file_touch: &FileTouchRow) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT INTO file_touch (tool_call_id, position, session_id, agent_id, path, was_changed)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(tool_call_id, position) DO NOTHING",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    file_touch.tool_call_id,
                    sqlite_integer(file_touch.position),
                    file_touch.session_id,
                    file_touch.agent_id,
                    file_touch.path,
                    file_touch.was_changed
                ])
            })
            .or_say("recording a file a tool call touched")?;
        Ok(())
    }

    pub fn record_first_tool_result(&self, tool_result: &ToolResultRow) -> Result<bool, String> {
        let rows_changed = self
            .connection
            .prepare_cached(
                "UPDATE tool_call SET returned_ms = ?2, result_json_bytes = ?3, is_error = ?4, result_byte_offset = ?5,
                 result_text_bytes = ?6, result_image_count = ?7, result_image_tokens = ?8,
                 result_record_id = ?9
                 WHERE tool_call_id = ?1 AND returned_ms IS NULL",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    tool_result.tool_call_id,
                    tool_result.returned_ms,
                    sqlite_integer(tool_result.result_json_bytes),
                    tool_result.is_error,
                    sqlite_integer(tool_result.result_byte_offset),
                    sqlite_integer(tool_result.result_text_bytes),
                    sqlite_integer(tool_result.result_image_count),
                    tool_result.result_image_tokens,
                    tool_result.result_record_id
                ])
            })
            .or_say("recording a tool result")?;
        Ok(rows_changed > 0)
    }

    pub fn tool_call_is_known(&self, tool_call_id: &str) -> Result<bool, String> {
        self.connection
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM tool_call WHERE tool_call_id = ?1)")
            .and_then(|mut statement| statement.query_row(params![tool_call_id], |row| row.get(0)))
            .or_say("looking up a tool call")
    }

    pub fn insert_agent_launch(&self, agent_launch: &AgentLaunchRow) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT INTO agent_launch (tool_call_id, session_id, agent_id, launcher, kind, description,
                 continues_an_agent, launched_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT(tool_call_id) DO NOTHING",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    agent_launch.tool_call_id,
                    agent_launch.session_id,
                    agent_launch.agent_id,
                    agent_launch.launcher,
                    agent_launch.kind,
                    agent_launch.description,
                    agent_launch.continues_an_agent,
                    agent_launch.launched_ms
                ])
            })
            .or_say("recording an agent launch")?;
        Ok(())
    }

    pub fn is_known_as_launched(&self, agent_id: &str) -> Result<bool, String> {
        self.connection
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM agent_run WHERE agent_id = ?1 AND was_launched = 1)",
            )
            .and_then(|mut statement| statement.query_row(params![agent_id], |row| row.get(0)))
            .or_say("looking up an agent run")
    }

    pub fn launch_is_known(&self, tool_call_id: &str) -> Result<bool, String> {
        self.connection
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM agent_launch WHERE tool_call_id = ?1)")
            .and_then(|mut statement| statement.query_row(params![tool_call_id], |row| row.get(0)))
            .or_say("looking up an agent launch")
    }

    pub fn called_tool(&self, tool_call_id: &str) -> Result<Option<CalledTool>, String> {
        self.connection
            .prepare_cached(
                "SELECT tool_call.tool_name, tool_call.session_id, tool_call.agent_id, tool_call.called_ms,
                        tool_call.call_record_id
                 FROM tool_call
                 WHERE tool_call.tool_call_id = ?1",
            )
            .and_then(|mut statement| {
                statement
                    .query_row(params![tool_call_id], |row| {
                        Ok(CalledTool {
                            tool_name: row.get(0)?,
                            session_id: row.get(1)?,
                            agent_id: row.get(2)?,
                            called_ms: row.get(3)?,
                            call_record_id: row.get(4)?,
                        })
                    })
                    .optional()
            })
            .or_say("looking up a tool call")
    }

    pub fn launch_awaits_its_agent(&self, tool_call_id: &str) -> Result<bool, String> {
        self.connection
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM agent_launch WHERE tool_call_id = ?1 AND launched_session_id IS NULL)",
            )
            .and_then(|mut statement| statement.query_row(params![tool_call_id], |row| row.get(0)))
            .or_say("looking up an agent launch")
    }

    pub fn record_launched_session(
        &self,
        tool_call_id: &str,
        launched_session_id: &str,
    ) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "UPDATE agent_launch SET launched_session_id = ?2
                 WHERE tool_call_id = ?1 AND launched_session_id IS NULL",
            )
            .and_then(|mut statement| statement.execute(params![tool_call_id, launched_session_id]))
            .or_say("recording which session an agent launch started")?;
        Ok(())
    }

    pub fn insert_squire_run(&self, squire_run: &SquireRunRow) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT INTO squire_run (session_id, kind, description) VALUES (?1, ?2, ?3)
                 ON CONFLICT(session_id) DO NOTHING",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    squire_run.session_id,
                    squire_run.kind,
                    squire_run.description
                ])
            })
            .or_say("recording a squire run")?;
        Ok(())
    }

    pub fn charkol_run_file_progress(&self, run: &str) -> Result<CharkolRunFileProgress, String> {
        self.connection
            .prepare_cached("SELECT bytes_read, lines_read FROM charkol_run_file WHERE run = ?1")
            .and_then(|mut statement| {
                statement
                    .query_row(params![run], |row| {
                        let bytes_read: i64 = row.get(0)?;
                        let lines_read: i64 = row.get(1)?;
                        Ok(CharkolRunFileProgress {
                            bytes_read: bytes_read.unsigned_abs(),
                            lines_read: lines_read.unsigned_abs(),
                        })
                    })
                    .optional()
            })
            .map(|progress| {
                progress.unwrap_or(CharkolRunFileProgress {
                    bytes_read: 0,
                    lines_read: 0,
                })
            })
            .or_say("reading how far a Charkol run file was read")
    }

    pub fn advance_charkol_run_file(
        &self,
        run: &str,
        progress: &CharkolRunFileProgress,
    ) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT INTO charkol_run_file (run, bytes_read, lines_read) VALUES (?1, ?2, ?3)
                 ON CONFLICT(run) DO UPDATE SET bytes_read = excluded.bytes_read, lines_read = excluded.lines_read",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    run,
                    sqlite_integer(progress.bytes_read),
                    sqlite_integer(progress.lines_read)
                ])
            })
            .or_say("recording how far a Charkol run file was read")?;
        Ok(())
    }

    pub fn charkol_runs_read(&self) -> Result<Vec<String>, String> {
        self.connection
            .prepare_cached("SELECT run FROM charkol_run_file ORDER BY run")
            .and_then(|mut statement| statement.query_map([], |row| row.get(0))?.collect())
            .or_say("listing the Charkol run files it read")
    }

    pub fn forget_charkol_run_file(&self, run: &str) -> Result<(), String> {
        self.connection
            .prepare_cached("DELETE FROM charkol_run_file WHERE run = ?1")
            .and_then(|mut statement| statement.execute(params![run]))
            .or_say("forgetting a Charkol run file that is gone")?;
        Ok(())
    }

    pub fn insert_charkol_task_turn(
        &self,
        key: &CharkolLineKey,
        turn: &CharkolTaskTurnRow,
    ) -> Result<u64, String> {
        self.connection
            .prepare_cached(
                "INSERT INTO charkol_task_turn (run, line_number, task_id, agent, provider, side,
                 claude_session, sent_ms, ended_ms, reached, compactions)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(run, line_number) DO NOTHING",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    key.run,
                    sqlite_integer(key.line_number),
                    turn.task_id,
                    turn.agent,
                    turn.provider,
                    turn.side,
                    turn.claude_session,
                    turn.sent_ms,
                    turn.ended_ms,
                    turn.reached,
                    turn.compactions
                ])
            })
            .map(|rows_added| rows_added as u64)
            .or_say("recording a Charkol task turn")
    }

    pub fn insert_charkol_task_finish(
        &self,
        key: &CharkolLineKey,
        finish: &CharkolTaskFinishRow,
    ) -> Result<u64, String> {
        self.connection
            .prepare_cached(
                "INSERT INTO charkol_task_finish (run, line_number, task_id, agent, agent_id, status,
                 failed_because, at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(run, line_number) DO NOTHING",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    key.run,
                    sqlite_integer(key.line_number),
                    finish.task_id,
                    finish.agent,
                    finish.agent_id,
                    finish.status,
                    finish.failed_because,
                    finish.at_ms
                ])
            })
            .map(|rows_added| rows_added as u64)
            .or_say("recording how a Charkol task finished")
    }

    pub fn insert_charkol_task_change(
        &self,
        key: &CharkolLineKey,
        change: &CharkolTaskChangeRow,
    ) -> Result<u64, String> {
        self.connection
            .prepare_cached(
                "INSERT INTO charkol_task_change (run, line_number, task_id, kind, at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(run, line_number) DO NOTHING",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    key.run,
                    sqlite_integer(key.line_number),
                    change.task_id,
                    change.kind,
                    change.at_ms
                ])
            })
            .map(|rows_added| rows_added as u64)
            .or_say("recording a Charkol task revert or reapply")
    }

    pub fn launches_to_link(&self) -> Result<Vec<UnlinkedLaunch>, String> {
        self.connection
            .prepare_cached(
                "SELECT tool_call_id, kind, description, launched_ms FROM launch_to_link
                 JOIN agent_launch USING (tool_call_id)
                 WHERE launched_session_id IS NULL
                 ORDER BY launched_ms",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| {
                        Ok(UnlinkedLaunch {
                            tool_call_id: row.get(0)?,
                            kind: row.get(1)?,
                            description: row.get(2)?,
                            launched_ms: row.get(3)?,
                        })
                    })?
                    .collect()
            })
            .or_say("listing agent launches without their agent")
    }

    pub fn forget_the_launches_to_link(&self) -> Result<(), String> {
        self.connection
            .execute_batch("DELETE FROM launch_to_link")
            .or_say("clearing the agent launches it looked at")
    }

    pub fn squire_runs_known(&self) -> Result<HashSet<String>, String> {
        self.connection
            .prepare_cached("SELECT session_id FROM squire_run")
            .and_then(|mut statement| statement.query_map([], |row| row.get(0))?.collect())
            .or_say("listing the squire runs it knows")
    }

    pub fn changed_sessions_without_a_squire_run(&self) -> Result<Vec<String>, String> {
        self.connection
            .prepare_cached(
                "SELECT session_id FROM agent_to_settle
                 JOIN session ON session.session_id = agent_to_settle.agent_id
                 WHERE NOT EXISTS (SELECT 1 FROM squire_run WHERE squire_run.session_id = session.session_id)",
            )
            .and_then(|mut statement| statement.query_map([], |row| row.get(0))?.collect())
            .or_say("listing the sessions that changed")
    }

    pub fn note_new_lines_of(&self, agent_id: &str) -> Result<(), String> {
        self.connection
            .prepare_cached("INSERT OR IGNORE INTO agent_to_settle (agent_id) VALUES (?1)")
            .and_then(|mut statement| statement.execute(params![agent_id]))
            .or_say("noting an agent with new lines")?;
        Ok(())
    }

    pub fn note_that_it_awaits_accounting(
        &self,
        session_id: &str,
        agent_id: &str,
    ) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT OR IGNORE INTO agent_to_account (agent_id, session_id) VALUES (?1, ?2)",
            )
            .and_then(|mut statement| statement.execute(params![agent_id, session_id]))
            .or_say("noting an agent that awaits accounting")?;
        Ok(())
    }

    pub fn agents_awaiting_accounting(&self) -> Result<Vec<AwaitingAccounting>, String> {
        self.connection
            .prepare_cached("SELECT session_id, agent_id FROM agent_to_account")
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| {
                        Ok(AwaitingAccounting {
                            session_id: row.get(0)?,
                            agent_id: row.get(1)?,
                        })
                    })?
                    .collect()
            })
            .or_say("listing the agents that await accounting")
    }

    pub fn note_that_it_was_accounted(&self, agent_id: &str) -> Result<(), String> {
        self.connection
            .prepare_cached("DELETE FROM agent_to_account WHERE agent_id = ?1")
            .and_then(|mut statement| statement.execute(params![agent_id]))
            .or_say("noting that an agent was accounted")?;
        Ok(())
    }

    pub fn bytes_read_of(&self, path: &str) -> Result<Option<u64>, String> {
        self.connection
            .prepare_cached("SELECT bytes_read FROM transcript_file WHERE path = ?1")
            .and_then(|mut statement| {
                statement
                    .query_row(params![path], |row| {
                        Ok(row.get::<_, i64>(0)?.unsigned_abs())
                    })
                    .optional()
            })
            .or_say("reading how far a transcript was read")
    }

    pub fn index_every_place(&self) -> Result<(), String> {
        self.connection
            .execute_batch(INDEXES_BY_PLACE)
            .or_say("indexing where each line stands")
    }

    pub fn expect_many_writes(&self, are_many: bool) -> Result<(), String> {
        let log_pages = if are_many {
            LOG_PAGES_BETWEEN_CHECKPOINTS_WHILE_MAKING_TABLES
        } else {
            LOG_PAGES_BETWEEN_CHECKPOINTS
        };
        self.connection
            .query_row(
                &format!("PRAGMA wal_autocheckpoint = {log_pages}"),
                [],
                |_| Ok(()),
            )
            .or_say("setting how often it moves its log into place")
    }

    pub fn note_that_its_tables_are_made(&self) -> Result<(), String> {
        self.connection
            .pragma_update(None, "user_version", STORE_SCHEMA_VERSION)
            .or_say("noting its layout")
    }

    pub fn earliest_unclaimed_squire_run_after(
        &self,
        launch: &UnlinkedLaunch,
    ) -> Result<Option<String>, String> {
        self.connection
            .prepare_cached(
                "SELECT squire_run.session_id FROM squire_run
                 JOIN session ON session.session_id = squire_run.session_id
                 WHERE squire_run.kind IS ?1 AND squire_run.description IS ?2
                   AND session.first_record_ms >= ?3
                   AND NOT EXISTS (SELECT 1 FROM agent_launch WHERE launched_session_id = squire_run.session_id)
                 ORDER BY session.first_record_ms LIMIT 1",
            )
            .and_then(|mut statement| {
                statement
                    .query_row(
                        params![launch.kind, launch.description, launch.launched_ms],
                        |row| row.get(0),
                    )
                    .optional()
            })
            .or_say("finding the squire run an agent launch started")
    }

    pub fn insert_prompt(&self, prompt: &PromptRow) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT INTO prompt (record_uuid, session_id, agent_id, sent_ms, is_meta, is_compact_summary,
                 content_json_bytes, transcript_file_id, byte_offset)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT(record_uuid) DO NOTHING",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    prompt.record_uuid,
                    prompt.session_id,
                    prompt.agent_id,
                    prompt.sent_ms,
                    prompt.is_meta,
                    prompt.is_compact_summary,
                    sqlite_integer(prompt.content_json_bytes),
                    prompt.transcript_file_id,
                    sqlite_integer(prompt.byte_offset)
                ])
            })
            .or_say("recording a prompt")?;
        Ok(())
    }

    pub fn insert_compaction(&self, compaction: &CompactionRow) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT INTO compaction (record_uuid, session_id, agent_id, at_ms, trigger_kind, tokens_before, tokens_after, duration_ms,
                 transcript_file_id, byte_offset)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) ON CONFLICT(record_uuid) DO NOTHING",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    compaction.record_uuid,
                    compaction.session_id,
                    compaction.agent_id,
                    compaction.at_ms,
                    compaction.trigger_kind,
                    compaction.tokens_before,
                    compaction.tokens_after,
                    compaction.duration_ms,
                    compaction.transcript_file_id,
                    sqlite_integer(compaction.byte_offset)
                ])
            })
            .or_say("recording a compaction")?;
        Ok(())
    }

    pub fn insert_attachment(&self, attachment: &AttachmentRow) -> Result<(), String> {
        self.connection
            .prepare_cached(
                "INSERT INTO attachment (record_uuid, session_id, agent_id, at_ms, attachment_kind, rendered_role,
                 rendered_json_bytes, transcript_file_id, byte_offset)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT(record_uuid) DO NOTHING",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    attachment.record_uuid,
                    attachment.session_id,
                    attachment.agent_id,
                    attachment.at_ms,
                    attachment.attachment_kind,
                    attachment.rendered_role,
                    sqlite_integer(attachment.rendered_json_bytes),
                    attachment.transcript_file_id,
                    sqlite_integer(attachment.byte_offset)
                ])
            })
            .or_say("recording an attachment")?;
        Ok(())
    }

    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    pub fn table_row_counts(&self) -> Result<Vec<(&'static str, u64)>, String> {
        COUNTED_TABLES
            .iter()
            .map(|table_name| {
                self.connection
                    .query_row(&format!("SELECT COUNT(*) FROM {table_name}"), [], |row| {
                        row.get::<_, i64>(0)
                    })
                    .map(|row_count| (*table_name, row_count.unsigned_abs()))
                    .or_say("counting its rows")
            })
            .collect()
    }
}
