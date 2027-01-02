pub const CHANGE_TRACKING_SCHEMA: &str = "
CREATE TABLE pending_agent_run (
    agent_id TEXT PRIMARY KEY
) WITHOUT ROWID;
CREATE TABLE pending_attribution (
    agent_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL
) WITHOUT ROWID;
CREATE TABLE pending_launch_link (
    tool_call_id TEXT PRIMARY KEY
) WITHOUT ROWID;
CREATE TABLE active_minute (
    agent_id TEXT NOT NULL,
    minute INTEGER NOT NULL,
    PRIMARY KEY (agent_id, minute)
) WITHOUT ROWID;
CREATE TABLE attribution_checkpoint (
    agent_id TEXT PRIMARY KEY,
    must_start_over INTEGER NOT NULL DEFAULT 0,
    byte_offset INTEGER NOT NULL,
    context_number INTEGER NOT NULL,
    last_context_piece_id INTEGER NOT NULL,
    measured_text_tokens REAL NOT NULL,
    measured_text_bytes REAL NOT NULL,
    requests INTEGER NOT NULL,
    prompt_tokens REAL NOT NULL,
    attributed_prompt_tokens REAL NOT NULL,
    output_tokens REAL NOT NULL,
    attributed_output_tokens REAL NOT NULL,
    shrinks_without_a_compaction INTEGER NOT NULL,
    growths_with_nothing_recorded INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE reader (
    reader_number INTEGER PRIMARY KEY,
    agent_id TEXT NOT NULL UNIQUE,
    session_id TEXT NOT NULL
);
CREATE INDEX reader_by_session ON reader (session_id);
CREATE TABLE seen_text (
    session_number INTEGER NOT NULL,
    text_key INTEGER NOT NULL,
    reader_number INTEGER NOT NULL,
    context_number INTEGER NOT NULL,
    was_first_written_by_an_agent INTEGER NOT NULL,
    PRIMARY KEY (session_number, text_key, reader_number)
) WITHOUT ROWID;
CREATE TABLE compared_tool_call (
    tool_call_id TEXT NOT NULL,
    is_a_tool_result INTEGER NOT NULL,
    PRIMARY KEY (tool_call_id, is_a_tool_result)
) WITHOUT ROWID;
CREATE INDEX agent_by_starting_call ON agent (started_by_tool_call_id);
CREATE INDEX agent_run_by_launcher ON agent_run (launched_by);
";

pub const BYTE_OFFSET_INDEXES: &str = "
CREATE INDEX IF NOT EXISTS request_by_place ON request (agent_id, first_entry_byte_offset);
CREATE INDEX IF NOT EXISTS tool_call_by_place ON tool_call (agent_id, call_byte_offset);
CREATE INDEX IF NOT EXISTS tool_call_by_result_place ON tool_call (agent_id, result_byte_offset);
CREATE INDEX IF NOT EXISTS prompt_by_place ON prompt (agent_id, byte_offset);
CREATE INDEX IF NOT EXISTS attachment_by_place ON attachment (agent_id, byte_offset);
CREATE INDEX IF NOT EXISTS compaction_by_place ON compaction (agent_id, byte_offset);
";

pub const CHANGE_TRACKING_TRIGGERS: &str = "
CREATE INDEX IF NOT EXISTS agent_launch_waiting ON agent_launch (kind, description) WHERE launched_session_id IS NULL;
CREATE INDEX IF NOT EXISTS squire_run_by_task ON squire_run (kind, description);

CREATE TRIGGER IF NOT EXISTS late_request AFTER INSERT ON request BEGIN
    UPDATE attribution_checkpoint SET must_start_over = 1
    WHERE agent_id = NEW.agent_id AND byte_offset >= NEW.first_entry_byte_offset AND must_start_over = 0;
END;
CREATE TRIGGER IF NOT EXISTS late_part_of_a_request AFTER UPDATE ON request BEGIN
    UPDATE attribution_checkpoint SET must_start_over = 1
    WHERE agent_id = NEW.agent_id AND byte_offset >= NEW.first_entry_byte_offset AND must_start_over = 0;
END;
CREATE TRIGGER IF NOT EXISTS late_prompt AFTER INSERT ON prompt BEGIN
    UPDATE attribution_checkpoint SET must_start_over = 1
    WHERE agent_id = NEW.agent_id AND byte_offset >= NEW.byte_offset AND must_start_over = 0;
END;
CREATE TRIGGER IF NOT EXISTS late_attachment AFTER INSERT ON attachment BEGIN
    UPDATE attribution_checkpoint SET must_start_over = 1
    WHERE agent_id = NEW.agent_id AND byte_offset >= NEW.byte_offset AND must_start_over = 0;
END;
CREATE TRIGGER IF NOT EXISTS late_compaction AFTER INSERT ON compaction BEGIN
    UPDATE attribution_checkpoint SET must_start_over = 1
    WHERE agent_id = NEW.agent_id AND byte_offset >= NEW.byte_offset AND must_start_over = 0;
END;
CREATE TRIGGER IF NOT EXISTS tool_called AFTER INSERT ON tool_call BEGIN
    UPDATE attribution_checkpoint SET must_start_over = 1
    WHERE agent_id = NEW.agent_id AND byte_offset >= NEW.call_byte_offset AND must_start_over = 0;
    INSERT OR IGNORE INTO active_minute VALUES (NEW.agent_id, NEW.called_ms / 60000);
    INSERT OR IGNORE INTO pending_agent_run
    SELECT agent_id FROM agent WHERE started_by_tool_call_id = NEW.tool_call_id;
END;
CREATE TRIGGER IF NOT EXISTS tool_returned AFTER UPDATE OF result_byte_offset ON tool_call BEGIN
    UPDATE attribution_checkpoint SET must_start_over = 1
    WHERE agent_id = NEW.agent_id AND byte_offset >= NEW.result_byte_offset AND must_start_over = 0;
    INSERT OR IGNORE INTO active_minute VALUES (NEW.agent_id, NEW.returned_ms / 60000);
    INSERT OR IGNORE INTO pending_agent_run
    SELECT agent.agent_id FROM agent_launch
    JOIN agent ON agent.session_id = agent_launch.launched_session_id
    WHERE agent_launch.tool_call_id = NEW.tool_call_id;
END;
CREATE TRIGGER IF NOT EXISTS agent_spoke AFTER INSERT ON message WHEN NEW.author IN ('session', 'agent') BEGIN
    INSERT OR IGNORE INTO active_minute VALUES (NEW.agent_id, NEW.at_ms / 60000);
END;
CREATE TRIGGER IF NOT EXISTS agent_appeared AFTER INSERT ON agent BEGIN
    INSERT OR IGNORE INTO pending_agent_run VALUES (NEW.agent_id);
END;
CREATE TRIGGER IF NOT EXISTS agent_changed AFTER UPDATE ON agent
WHEN OLD.agent_type IS NOT NEW.agent_type OR OLD.description IS NOT NEW.description
    OR OLD.started_by_tool_call_id IS NOT NEW.started_by_tool_call_id
    OR OLD.first_record_ms IS NOT NEW.first_record_ms OR OLD.last_record_ms IS NOT NEW.last_record_ms BEGIN
    INSERT OR IGNORE INTO pending_agent_run VALUES (NEW.agent_id);
END;
CREATE TRIGGER IF NOT EXISTS session_went_on AFTER UPDATE OF last_record_ms ON session
WHEN OLD.last_record_ms IS NOT NEW.last_record_ms BEGIN
    INSERT OR IGNORE INTO pending_agent_run VALUES (NEW.session_id);
END;
CREATE TRIGGER IF NOT EXISTS session_changed AFTER UPDATE ON session
WHEN OLD.first_record_ms IS NOT NEW.first_record_ms OR OLD.was_typed_into IS NOT NEW.was_typed_into
    OR OLD.custom_title IS NOT NEW.custom_title OR OLD.generated_title IS NOT NEW.generated_title BEGIN
    INSERT OR IGNORE INTO pending_agent_run SELECT agent_id FROM agent WHERE session_id = NEW.session_id;
END;
CREATE TRIGGER IF NOT EXISTS session_start_moved AFTER UPDATE OF first_record_ms ON session
WHEN OLD.first_record_ms IS NOT NEW.first_record_ms BEGIN
    INSERT OR IGNORE INTO pending_launch_link
    SELECT agent_launch.tool_call_id FROM squire_run
    JOIN agent_launch ON agent_launch.kind IS squire_run.kind AND agent_launch.description IS squire_run.description
    WHERE squire_run.session_id = NEW.session_id
      AND agent_launch.launched_session_id IS NULL AND agent_launch.continues_an_agent = 0;
END;
CREATE TRIGGER IF NOT EXISTS squire_run_found AFTER INSERT ON squire_run BEGIN
    INSERT OR IGNORE INTO pending_agent_run SELECT agent_id FROM agent WHERE session_id = NEW.session_id;
    INSERT OR IGNORE INTO pending_launch_link
    SELECT tool_call_id FROM agent_launch
    WHERE kind IS NEW.kind AND description IS NEW.description
      AND launched_session_id IS NULL AND continues_an_agent = 0;
END;
CREATE TRIGGER IF NOT EXISTS agent_launched AFTER INSERT ON agent_launch WHEN NEW.continues_an_agent = 0 BEGIN
    INSERT OR IGNORE INTO pending_launch_link VALUES (NEW.tool_call_id);
END;
CREATE TRIGGER IF NOT EXISTS launch_linked AFTER UPDATE OF launched_session_id ON agent_launch BEGIN
    INSERT OR IGNORE INTO pending_agent_run SELECT agent_id FROM agent WHERE session_id = NEW.launched_session_id;
END;
";
