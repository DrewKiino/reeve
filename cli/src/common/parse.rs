use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::value::RawValue;

use crate::common::rereading::{input_of_a_tool_call, transcript_line_at};
use crate::common::shell_command::{read_shell_command, FileTouched};
use crate::common::store::{
    AgentLaunchRow, AgentRow, AttachmentRow, BashProgramRow, CompactionRow, FileTouchRow,
    PromptRow, RequestAttemptRow, RequestEntryRow, SessionFacts, Store, ToolCallRow, ToolResultRow,
    TranscriptFileProgress,
};
use crate::common::timestamp::unix_milliseconds_from_iso_timestamp;
use crate::common::tool_result_pictures::{measure_tool_result, ToolResultMeasure};
use crate::common::transcript_files::TranscriptFile;
use crate::common::transcript_records::{
    AgentLaunchInput, ApiRequestRecord, AssistantRecord, AttachmentRecord, CompactBoundaryRecord,
    ContentBlock, CostStateRecord, RecordHead, TitleRecord, ToolInput, UserRecord,
};
use crate::sys::{home_folder, in_one_spelling};

const READ_BUFFER_BYTES: usize = 1 << 20;
const LINE_END: u8 = b'\n';
const SYNTHETIC_MODEL_NAME: &str = "<synthetic>";
const RECORD_WITHOUT_A_TYPE: &str = "no-type";
const TOOL_USE_BLOCK: &str = "tool_use";
const BASH_TOOL_NAME: &str = "Bash";
const TOOL_THAT_READS_A_FILE: &str = "Read";
const TOOLS_THAT_CHANGE_THE_FILE_THEY_NAME: [&str; 4] =
    ["Edit", "Write", "MultiEdit", "NotebookEdit"];
const TOOL_RESULT_BLOCK: &str = "tool_result";
const TEXT_BLOCK: &str = "text";
const THINKING_BLOCK: &str = "thinking";
const ATTACHMENT_WITHOUT_A_KIND: &str = "no-kind";
const JSON_STRING_QUOTE_BYTES: usize = 2;
const MCP_TOOL_PREFIX: &str = "mcp__";
const MCP_SERVER_AND_TOOL_SEPARATOR: &str = "__";
const SQUIRE_SERVER_NAME_PART: &str = "squire";
const SQUIRE_LAUNCH_TOOL_PREFIX: &str = "launch_";

static SESSION_ID_IN_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
        .expect("the session id pattern is a valid regular expression")
});

const RECORD_TYPES_SKIPPED_ON_PURPOSE: [&str; 21] = [
    "agent-name",
    "api-request-blob",
    "api-request-shape",
    "artifact-autoreact-ledger",
    "artifact-comment-monitor",
    "atis-latch",
    "bridge-session",
    "data-flow-incomplete",
    "data-flow-records",
    "derived-from",
    "file-history-delta",
    "file-history-snapshot",
    "fork-context-ref",
    "frame-link",
    "history-suppression",
    "last-prompt",
    "mode",
    "pr-link",
    "queue-operation",
    "session-owner",
    "tools-used",
];

const SYSTEM_SUBTYPES_SKIPPED_ON_PURPOSE: [&str; 5] = [
    "api_error",
    "informational",
    "local_command",
    "model_refusal_fallback",
    "stop_hook_summary",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RecordHandling {
    Read,
    SkippedOnPurpose,
    NotRecognised,
}

impl RecordHandling {
    fn stored_name(self) -> &'static str {
        match self {
            RecordHandling::Read => "read",
            RecordHandling::SkippedOnPurpose => "skipped",
            RecordHandling::NotRecognised => "not recognised",
        }
    }
}

pub struct RecordTypeTally {
    pub handling: RecordHandling,
    pub record_count: u64,
    pub byte_count: u64,
}

#[derive(Default)]
pub struct FileParseOutcome {
    pub bytes_added: u64,
    pub lines_added: u64,
    pub unparseable_lines: u64,
    pub was_read_again_from_its_first_line: bool,
    pub synthetic_assistant_entries: u64,
    pub requests_held_by_another_file: u64,
    pub tool_results_without_a_call: u64,
    pub sidechain_entries_in_a_main_thread_file: u64,
    pub record_type_tallies: HashMap<String, RecordTypeTally>,
}

enum RecordKind {
    Assistant,
    User,
    ApiRequest,
    CompactBoundary,
    Attachment,
    Title,
    CostState,
    Other(RecordHandling),
}

struct FileReading<'reading> {
    store: &'reading Store,
    transcript_file: &'reading TranscriptFile,
    transcript_file_id: i64,
    outcome: FileParseOutcome,
    request_is_held_by_another_file: HashMap<String, bool>,
    session_facts: SessionFacts,
    harness_version: Option<String>,
    working_directory: Option<String>,
    home_directory: Option<String>,
}

pub fn parse_transcript_file(
    store: &Store,
    transcript_file: &TranscriptFile,
) -> Result<FileParseOutcome, String> {
    let transcript_path = transcript_file.path.display().to_string();
    let checkpoint = store.transcript_file_checkpoint(
        &transcript_path,
        &transcript_file.session_id,
        &transcript_file.agent_id,
    )?;
    let file = File::open(&transcript_file.path)
        .map_err(|error| format!("{transcript_path} cannot be opened: {error}"))?;
    let file_length = file
        .metadata()
        .map_err(|error| format!("{transcript_path} cannot be measured: {error}"))?
        .len();
    let mut reading = FileReading {
        store,
        transcript_file,
        transcript_file_id: checkpoint.transcript_file_id,
        outcome: FileParseOutcome::default(),
        request_is_held_by_another_file: HashMap::new(),
        session_facts: SessionFacts::default(),
        harness_version: None,
        working_directory: None,
        home_directory: home_folder().and_then(|home| home.to_str().map(in_one_spelling)),
    };
    store.begin()?;
    let read_from_byte = if file_length < checkpoint.bytes_read {
        None
    } else {
        Some(checkpoint.bytes_read)
    };
    match reading.read_new_lines(file, read_from_byte) {
        Ok(()) => {
            store.commit()?;
            Ok(reading.outcome)
        }
        Err(store_failure) => {
            store.roll_back();
            Err(store_failure)
        }
    }
}

impl FileReading<'_> {
    fn read_new_lines(&mut self, file: File, read_from_byte: Option<u64>) -> Result<(), String> {
        let transcript_path = self.transcript_file.path.display().to_string();
        let first_new_byte = match read_from_byte {
            Some(first_new_byte) => first_new_byte,
            None => {
                self.store
                    .forget_transcript_file_progress(self.transcript_file_id)?;
                self.outcome.was_read_again_from_its_first_line = true;
                0
            }
        };
        self.record_session_and_agent()?;
        let mut reader = BufReader::with_capacity(READ_BUFFER_BYTES, file);
        reader
            .seek(SeekFrom::Start(first_new_byte))
            .map_err(|error| {
                format!("{transcript_path} cannot be read from byte {first_new_byte}: {error}")
            })?;
        let mut line_byte_offset = first_new_byte;
        let mut line_with_its_end = Vec::new();
        loop {
            line_with_its_end.clear();
            let line_byte_count = reader
                .read_until(LINE_END, &mut line_with_its_end)
                .map_err(|error| {
                    format!("{transcript_path} cannot be read at byte {line_byte_offset}: {error}")
                })?;
            if line_with_its_end.last() != Some(&LINE_END) {
                break;
            }
            let line = &line_with_its_end[..line_with_its_end.len() - 1];
            if !line.is_empty() {
                self.read_line(line, line_byte_offset)?;
                self.outcome.lines_added += 1;
            }
            line_byte_offset += line_byte_count as u64;
        }
        self.outcome.bytes_added = line_byte_offset - first_new_byte;
        self.store
            .apply_session_facts(&self.transcript_file.session_id, &self.session_facts)?;
        for (record_type, tally) in &self.outcome.record_type_tallies {
            self.store.add_record_type_count(
                self.transcript_file_id,
                record_type,
                tally.handling.stored_name(),
                tally.record_count,
                tally.byte_count,
            )?;
        }
        self.store.advance_transcript_file(&TranscriptFileProgress {
            transcript_file_id: self.transcript_file_id,
            bytes_read: line_byte_offset,
            lines_added: self.outcome.lines_added,
            unparseable_lines_added: self.outcome.unparseable_lines,
            harness_version: self.harness_version.as_deref(),
        })
    }

    fn record_session_and_agent(&self) -> Result<(), String> {
        let transcript_file = self.transcript_file;
        self.store
            .ensure_session(&transcript_file.session_id, &transcript_file.project_folder)?;
        let subagent_meta = transcript_file.subagent_meta();
        self.store.upsert_agent(&AgentRow {
            agent_id: &transcript_file.agent_id,
            session_id: &transcript_file.session_id,
            is_main_thread: transcript_file.is_main_thread,
            agent_type: subagent_meta.agent_type.as_deref(),
            description: subagent_meta.description.as_deref(),
            requested_model: subagent_meta.model.as_deref(),
            effort: subagent_meta.effort.as_deref(),
            spawn_depth: subagent_meta.spawn_depth,
            started_by_tool_call_id: subagent_meta.tool_use_id.as_deref(),
        })
    }

    fn read_line(&mut self, line: &[u8], line_byte_offset: u64) -> Result<(), String> {
        let Ok(head) = serde_json::from_slice::<RecordHead>(line) else {
            self.outcome.unparseable_lines += 1;
            return Ok(());
        };
        let record_ms = head
            .timestamp
            .as_deref()
            .and_then(unix_milliseconds_from_iso_timestamp);
        self.note_record_time(record_ms);
        if head.version.is_some() {
            self.harness_version = head.version;
        }
        if let Some(working_directory) = head.cwd.as_deref().map(in_one_spelling) {
            if self.session_facts.working_directory.is_none() && self.transcript_file.is_main_thread
            {
                self.session_facts.working_directory = Some(working_directory.clone());
            }
            self.working_directory = Some(working_directory);
        }
        let record_type = head.record_type.as_deref().unwrap_or(RECORD_WITHOUT_A_TYPE);
        let (counted_as, record_kind) = classify_record(record_type, head.subtype.as_deref());
        let was_understood = match record_kind {
            RecordKind::Assistant => {
                if self.transcript_file.is_main_thread && head.is_sidechain == Some(true) {
                    self.outcome.sidechain_entries_in_a_main_thread_file += 1;
                }
                self.read_assistant_record(line, line_byte_offset, record_ms)?
            }
            RecordKind::User => self.read_user_record(line, line_byte_offset, record_ms)?,
            RecordKind::ApiRequest => self.read_api_request_record(line, record_ms)?,
            RecordKind::CompactBoundary => {
                self.read_compact_boundary_record(line, line_byte_offset, record_ms)?
            }
            RecordKind::Attachment => {
                self.read_attachment_record(line, line_byte_offset, record_ms)?
            }
            RecordKind::Title => self.read_title_record(line),
            RecordKind::CostState => self.read_cost_state_record(line),
            RecordKind::Other(_) => true,
        };
        if !was_understood {
            self.outcome.unparseable_lines += 1;
        }
        let handling = match record_kind {
            RecordKind::Other(handling) => handling,
            _ => RecordHandling::Read,
        };
        let tally = self
            .outcome
            .record_type_tallies
            .entry(counted_as)
            .or_insert(RecordTypeTally {
                handling,
                record_count: 0,
                byte_count: 0,
            });
        tally.record_count += 1;
        tally.byte_count += line.len() as u64 + 1;
        Ok(())
    }

    fn note_record_time(&mut self, record_ms: Option<i64>) {
        let Some(record_ms) = record_ms else {
            return;
        };
        let facts = &mut self.session_facts;
        facts.first_record_ms = Some(
            facts
                .first_record_ms
                .map_or(record_ms, |earliest| earliest.min(record_ms)),
        );
        facts.last_record_ms = Some(
            facts
                .last_record_ms
                .map_or(record_ms, |latest| latest.max(record_ms)),
        );
    }

    fn read_assistant_record(
        &mut self,
        line: &[u8],
        line_byte_offset: u64,
        record_ms: Option<i64>,
    ) -> Result<bool, String> {
        let Ok(record) = serde_json::from_slice::<AssistantRecord>(line) else {
            return Ok(false);
        };
        let (Some(entry_ms), Some(message)) = (record_ms, record.message) else {
            return Ok(false);
        };
        if message.model.as_deref() == Some(SYNTHETIC_MODEL_NAME) {
            self.outcome.synthetic_assistant_entries += 1;
            return Ok(true);
        }
        let Some(message_id) = message.id.as_deref() else {
            return Ok(false);
        };
        if self.request_belongs_to_another_file(message_id)? {
            return Ok(true);
        }
        let content_blocks = match message
            .content
            .map(|content| content.get())
            .filter(|content| content.starts_with('['))
        {
            Some(content_blocks) => serde_json::from_str::<Vec<ContentBlock>>(content_blocks).ok(),
            None => Some(Vec::new()),
        };
        let content_blocks_were_understood = content_blocks.is_some();
        let content_blocks = content_blocks.unwrap_or_default();
        let usage = message.usage.unwrap_or_default();
        let cache_write_by_lifetime = usage.cache_creation.unwrap_or_default();
        self.store.upsert_request_entry(&RequestEntryRow {
            message_id,
            session_id: &self.transcript_file.session_id,
            agent_id: &self.transcript_file.agent_id,
            request_ref: record.request_ref.as_deref(),
            api_request_id: record.request_id.as_deref(),
            model: message.model.as_deref(),
            entry_ms,
            input_tokens: usage.input_tokens.unwrap_or(0),
            output_tokens: usage.output_tokens.unwrap_or(0),
            cache_write_tokens: usage.cache_creation_input_tokens.unwrap_or(0),
            cache_write_5m_tokens: cache_write_by_lifetime
                .ephemeral_5m_input_tokens
                .unwrap_or(0),
            cache_write_1h_tokens: cache_write_by_lifetime
                .ephemeral_1h_input_tokens
                .unwrap_or(0),
            cache_read_tokens: usage.cache_read_input_tokens.unwrap_or(0),
            thinking_tokens: usage
                .output_tokens_details
                .and_then(|details| details.thinking_tokens)
                .unwrap_or(0),
            text_json_bytes: bytes_of_blocks(&content_blocks, TEXT_BLOCK, |block| block.text),
            thinking_json_bytes: bytes_of_blocks(&content_blocks, THINKING_BLOCK, |block| {
                block.thinking
            }),
            stop_reason: message.stop_reason.as_deref(),
            transcript_file_id: self.transcript_file_id,
            entry_byte_offset: line_byte_offset,
        })?;
        if !content_blocks_were_understood {
            return Ok(false);
        }
        for block in content_blocks {
            if block.block_type.as_deref() != Some(TOOL_USE_BLOCK) {
                continue;
            }
            let (Some(tool_call_id), Some(tool_name)) =
                (block.id.as_deref(), block.name.as_deref())
            else {
                return Ok(false);
            };
            self.store.insert_tool_call(&ToolCallRow {
                tool_call_id,
                message_id,
                session_id: &self.transcript_file.session_id,
                agent_id: &self.transcript_file.agent_id,
                tool_name,
                called_ms: entry_ms,
                input_json_bytes: block.input.map_or(0, |input| input.get().len()),
                transcript_file_id: self.transcript_file_id,
                call_byte_offset: line_byte_offset,
            })?;
            self.record_what_a_tool_call_touched(tool_call_id, tool_name, block.input)?;
            if is_a_squire_launch(tool_name) {
                self.record_agent_launch(tool_call_id, tool_name, entry_ms, block.input)?;
            }
        }
        Ok(true)
    }

    fn record_agent_launch(
        &self,
        tool_call_id: &str,
        tool_name: &str,
        launched_ms: i64,
        tool_input: Option<&RawValue>,
    ) -> Result<(), String> {
        let launch_input = tool_input
            .and_then(|tool_input| serde_json::from_str::<AgentLaunchInput>(tool_input.get()).ok());
        let launch_input = launch_input.as_ref();
        self.store.insert_agent_launch(&AgentLaunchRow {
            tool_call_id,
            session_id: &self.transcript_file.session_id,
            agent_id: &self.transcript_file.agent_id,
            launcher: tool_name,
            kind: launch_input.and_then(|input| input.subagent_type.as_deref()),
            description: launch_input.and_then(|input| input.description.as_deref()),
            continues_an_agent: launch_input.is_some_and(|input| input.continue_agent.is_some()),
            launched_ms,
        })
    }

    fn record_the_launch_a_result_names(
        &self,
        tool_call_id: &str,
        launched_session_id: &str,
    ) -> Result<(), String> {
        let Some(called_tool) = self.store.called_tool(tool_call_id)? else {
            return Ok(());
        };
        let call_line = File::open(&called_tool.transcript_path)
            .ok()
            .and_then(|mut file| transcript_line_at(&mut file, called_tool.call_byte_offset));
        let launch_input = call_line
            .as_deref()
            .and_then(|line| input_of_a_tool_call(line, tool_call_id))
            .and_then(|input| serde_json::from_str::<AgentLaunchInput>(input).ok());
        let launch_input = launch_input.as_ref();
        self.store.insert_agent_launch(&AgentLaunchRow {
            tool_call_id,
            session_id: &called_tool.session_id,
            agent_id: &called_tool.agent_id,
            launcher: &called_tool.tool_name,
            kind: launch_input.and_then(|input| input.subagent_type.as_deref()),
            description: launch_input.and_then(|input| input.description.as_deref()),
            continues_an_agent: launch_input.is_some_and(|input| input.continue_agent.is_some()),
            launched_ms: called_tool.called_ms,
        })?;
        self.store
            .record_launched_session(tool_call_id, launched_session_id)
    }

    fn record_what_a_tool_call_touched(
        &self,
        tool_call_id: &str,
        tool_name: &str,
        tool_input: Option<&RawValue>,
    ) -> Result<(), String> {
        let changes_the_file_it_names = TOOLS_THAT_CHANGE_THE_FILE_THEY_NAME.contains(&tool_name);
        let names_a_file = changes_the_file_it_names || tool_name == TOOL_THAT_READS_A_FILE;
        if tool_name != BASH_TOOL_NAME && !names_a_file {
            return Ok(());
        }
        let Some(tool_input) = tool_input
            .and_then(|tool_input| serde_json::from_str::<ToolInput>(tool_input.get()).ok())
        else {
            return Ok(());
        };
        let files_touched = if names_a_file {
            tool_input
                .file_path
                .or(tool_input.notebook_path)
                .map(|path| FileTouched {
                    path: in_one_spelling(&path),
                    was_changed: changes_the_file_it_names,
                })
                .into_iter()
                .collect()
        } else {
            let Some(shell_command) = tool_input.command else {
                return Ok(());
            };
            let shell_command_reading = read_shell_command(
                &shell_command,
                self.working_directory.as_deref(),
                self.home_directory.as_deref(),
            );
            for (position, program_run) in shell_command_reading.program_runs.iter().enumerate() {
                self.store.insert_bash_program(&BashProgramRow {
                    tool_call_id,
                    position,
                    session_id: &self.transcript_file.session_id,
                    program: &program_run.program,
                    subcommand: program_run.subcommand.as_deref(),
                })?;
            }
            shell_command_reading.files_touched
        };
        for (position, file_touched) in files_touched.iter().enumerate() {
            self.store.insert_file_touch(&FileTouchRow {
                tool_call_id,
                position,
                session_id: &self.transcript_file.session_id,
                agent_id: &self.transcript_file.agent_id,
                path: &file_touched.path,
                was_changed: file_touched.was_changed,
            })?;
        }
        Ok(())
    }

    fn request_belongs_to_another_file(&mut self, message_id: &str) -> Result<bool, String> {
        if let Some(is_held_by_another_file) = self.request_is_held_by_another_file.get(message_id)
        {
            return Ok(*is_held_by_another_file);
        }
        let holding_file_id = self.store.transcript_file_holding_request(message_id)?;
        let is_held_by_another_file = holding_file_id
            .is_some_and(|holding_file_id| holding_file_id != self.transcript_file_id);
        if is_held_by_another_file {
            self.outcome.requests_held_by_another_file += 1;
        }
        self.request_is_held_by_another_file
            .insert(message_id.to_owned(), is_held_by_another_file);
        Ok(is_held_by_another_file)
    }

    fn read_user_record(
        &mut self,
        line: &[u8],
        line_byte_offset: u64,
        record_ms: Option<i64>,
    ) -> Result<bool, String> {
        let Ok(record) = serde_json::from_slice::<UserRecord>(line) else {
            return Ok(false);
        };
        let (Some(record_ms), Some(content)) = (
            record_ms,
            record.message.and_then(|message| message.content),
        ) else {
            return Ok(false);
        };
        let content = content.get();
        let mut holds_a_tool_result = false;
        if content.starts_with('[') {
            let Ok(content_blocks) = serde_json::from_str::<Vec<ContentBlock>>(content) else {
                return Ok(false);
            };
            for block in content_blocks {
                if block.block_type.as_deref() != Some(TOOL_RESULT_BLOCK) {
                    continue;
                }
                holds_a_tool_result = true;
                let Some(tool_call_id) = block.tool_use_id.as_deref() else {
                    return Ok(false);
                };
                let result_measure = block
                    .content
                    .map_or(ToolResultMeasure::EMPTY, measure_tool_result);
                let was_the_first_result = self.store.record_first_tool_result(&ToolResultRow {
                    tool_call_id,
                    returned_ms: record_ms,
                    result_json_bytes: block.content.map_or(0, |result| result.get().len()),
                    result_text_bytes: result_measure.text_bytes,
                    result_image_count: result_measure.image_count,
                    result_image_tokens: result_measure.image_tokens,
                    is_error: block.is_error.unwrap_or(false),
                    result_byte_offset: line_byte_offset,
                })?;
                if !was_the_first_result && !self.store.tool_call_is_known(tool_call_id)? {
                    self.outcome.tool_results_without_a_call += 1;
                }
                let launched_session_id = block
                    .content
                    .filter(|_| !block.is_error.unwrap_or(false))
                    .and_then(|result| {
                        SESSION_ID_IN_TEXT
                            .find_iter(result.get())
                            .map(|session_id| session_id.as_str())
                            .find(|session_id| *session_id != self.transcript_file.session_id)
                    });
                if let Some(launched_session_id) = launched_session_id {
                    if self.store.launch_awaits_its_agent(tool_call_id)? {
                        self.store
                            .record_launched_session(tool_call_id, launched_session_id)?;
                    } else if !self.store.launch_is_known(tool_call_id)? {
                        self.record_the_launch_a_result_names(tool_call_id, launched_session_id)?;
                    }
                }
            }
        }
        if holds_a_tool_result {
            return Ok(true);
        }
        let Some(record_uuid) = record.uuid.as_deref() else {
            return Ok(false);
        };
        self.store.insert_prompt(&PromptRow {
            record_uuid,
            session_id: &self.transcript_file.session_id,
            agent_id: &self.transcript_file.agent_id,
            sent_ms: record_ms,
            is_meta: record.is_meta.unwrap_or(false),
            is_compact_summary: record.is_compact_summary.unwrap_or(false),
            content_json_bytes: content.len(),
            transcript_file_id: self.transcript_file_id,
            byte_offset: line_byte_offset,
        })?;
        Ok(true)
    }

    fn read_api_request_record(
        &mut self,
        line: &[u8],
        record_ms: Option<i64>,
    ) -> Result<bool, String> {
        let Ok(record) = serde_json::from_slice::<ApiRequestRecord>(line) else {
            return Ok(false);
        };
        let (Some(started_ms), Some(request_ref)) = (record_ms, record.id.as_deref()) else {
            return Ok(false);
        };
        self.store.insert_request_attempt(&RequestAttemptRow {
            request_ref,
            session_id: &self.transcript_file.session_id,
            agent_id: &self.transcript_file.agent_id,
            started_ms,
            model: record.params.and_then(|params| params.model).as_deref(),
        })?;
        Ok(true)
    }

    fn read_attachment_record(
        &mut self,
        line: &[u8],
        line_byte_offset: u64,
        record_ms: Option<i64>,
    ) -> Result<bool, String> {
        let Ok(record) = serde_json::from_slice::<AttachmentRecord>(line) else {
            return Ok(false);
        };
        let (Some(at_ms), Some(record_uuid)) = (record_ms, record.uuid.as_deref()) else {
            return Ok(false);
        };
        let rendered_json_bytes = record
            .rendered
            .unwrap_or_default()
            .iter()
            .map(|rendered_part| {
                rendered_part
                    .content
                    .map_or(0, |content| content.get().len())
            })
            .sum();
        self.store.insert_attachment(&AttachmentRow {
            record_uuid,
            session_id: &self.transcript_file.session_id,
            agent_id: &self.transcript_file.agent_id,
            at_ms,
            attachment_kind: record
                .attachment
                .and_then(|attachment| attachment.kind)
                .as_deref()
                .unwrap_or(ATTACHMENT_WITHOUT_A_KIND),
            rendered_role: record.rendered_role.as_deref(),
            rendered_json_bytes,
            transcript_file_id: self.transcript_file_id,
            byte_offset: line_byte_offset,
        })?;
        Ok(true)
    }

    fn read_compact_boundary_record(
        &mut self,
        line: &[u8],
        line_byte_offset: u64,
        record_ms: Option<i64>,
    ) -> Result<bool, String> {
        let Ok(record) = serde_json::from_slice::<CompactBoundaryRecord>(line) else {
            return Ok(false);
        };
        let (Some(at_ms), Some(record_uuid), Some(compact_metadata)) =
            (record_ms, record.uuid.as_deref(), record.compact_metadata)
        else {
            return Ok(false);
        };
        self.store.insert_compaction(&CompactionRow {
            record_uuid,
            session_id: &self.transcript_file.session_id,
            agent_id: &self.transcript_file.agent_id,
            at_ms,
            trigger_kind: compact_metadata.trigger.as_deref(),
            tokens_before: compact_metadata.pre_tokens,
            tokens_after: compact_metadata.post_tokens,
            duration_ms: compact_metadata.duration_ms,
            transcript_file_id: self.transcript_file_id,
            byte_offset: line_byte_offset,
        })?;
        Ok(true)
    }

    fn read_title_record(&mut self, line: &[u8]) -> bool {
        let Ok(record) = serde_json::from_slice::<TitleRecord>(line) else {
            return false;
        };
        if record.custom_title.is_some() {
            self.session_facts.custom_title = record.custom_title;
        }
        if record.ai_title.is_some() {
            self.session_facts.generated_title = record.ai_title;
        }
        true
    }

    fn read_cost_state_record(&mut self, line: &[u8]) -> bool {
        let Ok(record) = serde_json::from_slice::<CostStateRecord>(line) else {
            return false;
        };
        self.session_facts.harness_cost_usd = record.total_cost_usd;
        self.session_facts.harness_total_duration_ms = record.total_duration_ms;
        self.session_facts.harness_model_duration_ms = record.total_model_duration_ms;
        self.session_facts.harness_tool_duration_ms = record.total_tool_duration_ms;
        true
    }
}

fn mcp_server_and_tool(tool_name: &str) -> Option<(&str, &str)> {
    tool_name
        .strip_prefix(MCP_TOOL_PREFIX)
        .and_then(|server_and_tool| server_and_tool.rsplit_once(MCP_SERVER_AND_TOOL_SEPARATOR))
}

pub fn tool_name_without_its_server(tool_name: &str) -> &str {
    mcp_server_and_tool(tool_name).map_or(tool_name, |(_, tool)| tool)
}

fn is_a_squire_launch(tool_name: &str) -> bool {
    mcp_server_and_tool(tool_name).is_some_and(|(server, tool)| {
        server.contains(SQUIRE_SERVER_NAME_PART) && tool.starts_with(SQUIRE_LAUNCH_TOOL_PREFIX)
    })
}

fn bytes_of_blocks<'line>(
    content_blocks: &[ContentBlock<'line>],
    block_type: &str,
    json_string_of: impl Fn(&ContentBlock<'line>) -> Option<&'line RawValue>,
) -> usize {
    content_blocks
        .iter()
        .filter(|block| block.block_type.as_deref() == Some(block_type))
        .filter_map(&json_string_of)
        .map(|json_string| {
            json_string
                .get()
                .len()
                .saturating_sub(JSON_STRING_QUOTE_BYTES)
        })
        .sum()
}

fn classify_record(record_type: &str, subtype: Option<&str>) -> (String, RecordKind) {
    match record_type {
        "attachment" => (record_type.to_owned(), RecordKind::Attachment),
        "assistant" => (record_type.to_owned(), RecordKind::Assistant),
        "user" => (record_type.to_owned(), RecordKind::User),
        "api-request" => (record_type.to_owned(), RecordKind::ApiRequest),
        "custom-title" | "ai-title" => (record_type.to_owned(), RecordKind::Title),
        "cost-state" => (record_type.to_owned(), RecordKind::CostState),
        "system" => {
            let subtype = subtype.unwrap_or("no-subtype");
            let counted_as = format!("system/{subtype}");
            if subtype == "compact_boundary" {
                (counted_as, RecordKind::CompactBoundary)
            } else if SYSTEM_SUBTYPES_SKIPPED_ON_PURPOSE.contains(&subtype) {
                (
                    counted_as,
                    RecordKind::Other(RecordHandling::SkippedOnPurpose),
                )
            } else {
                (counted_as, RecordKind::Other(RecordHandling::NotRecognised))
            }
        }
        _ if RECORD_TYPES_SKIPPED_ON_PURPOSE.contains(&record_type) => (
            record_type.to_owned(),
            RecordKind::Other(RecordHandling::SkippedOnPurpose),
        ),
        _ => (
            record_type.to_owned(),
            RecordKind::Other(RecordHandling::NotRecognised),
        ),
    }
}
