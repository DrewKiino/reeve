use std::path::Path;

use rusqlite::types::Value as SqliteValue;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Params, Row, Statement};
use serde_json::{json, Map, Number, Value};

use crate::list_prices::{list_price_as_a_query_table, COST_OF_A_REQUEST_AT_LIST_PRICES};
use crate::parse::SQUIRE_LAUNCHER;
use crate::transcript_text::what_a_tool_call_did;

const TOOLS_THAT_WAIT_ON_THE_PERSON: &str = "('AskUserQuestion', 'ExitPlanMode')";
const MILLISECONDS_PER_HOUR: i64 = 3_600_000;
const BASH_CALL_THAT_RAN_NO_PROGRAM: &str = "no program";
const MOST_AGENTS_COUNTED_APART: i64 = 10;
const COSTLIEST_FILES_LISTED: i64 = 30;
const LAUNCHED_BY_THE_AGENT_TOOL: &str = "Agent tool";
const SQUIRE_KINDS_BY_THEIR_NAME_TODAY: [(&str, &str); 2] =
    [("Explore", "explorer"), ("general-purpose", "builder")];
const SQUIRE_KIND_AND_THE_AGENT_TOOL_ROLE_IT_REPLACED: [(&str, &str); 6] = [
    ("explorer", "Explore"),
    ("challenger", "Explore"),
    ("simplifier", "Explore"),
    ("builder", "general-purpose"),
    ("spiker", "general-purpose"),
    ("reviewer", "lean-reviewer"),
];
const FIRST_LAUNCH_OF_AN_AGENT: &str =
    "ORDER BY first.continues_an_agent, first.launched_ms LIMIT 1";
const LAUNCH_WHOSE_AGENT_STARTED_AFTER_IT: &str = "linked_launch AS (
    SELECT launch.* FROM agent_launch AS launch
    JOIN session AS launched ON launched.session_id = launch.launched_session_id
    WHERE launched.first_record_ms >= (
        SELECT MIN(earliest.launched_ms) FROM agent_launch AS earliest
        WHERE earliest.session_id = launch.session_id
          AND earliest.launched_session_id = launch.launched_session_id))";
const SHARE_OF_A_RESULT_STILL_IN_CONTEXT: &str =
    "COALESCE(reread.passage_bytes_still_in_context, 0) * 1.0 / MAX(COALESCE(reread.text_bytes, 0), 1)";
const SHARE_OF_A_RESULT_FROM_AN_EARLIER_CONTEXT: &str =
    "COALESCE(reread.passage_bytes_from_an_earlier_context, 0) * 1.0 / MAX(COALESCE(reread.text_bytes, 0), 1)";
const SHARE_OF_A_RESULT_ANOTHER_AGENT_READ: &str =
    "COALESCE(reread.passage_bytes_another_agent_read, 0) * 1.0 / MAX(COALESCE(reread.text_bytes, 0), 1)";
const SHARE_OF_A_RESULT_ANOTHER_AGENT_WROTE: &str =
    "COALESCE(reread.passage_bytes_another_agent_wrote, 0) * 1.0 / MAX(COALESCE(reread.text_bytes, 0), 1)";
const SHARE_OF_A_RESULT_WHOSE_LINES_WERE_SEEN_BEFORE: &str =
    "(COALESCE(reread.line_bytes_still_in_context, 0) + COALESCE(reread.line_bytes_from_an_earlier_context, 0)
      + COALESCE(reread.line_bytes_another_agent_read, 0) + COALESCE(reread.line_bytes_another_agent_wrote, 0))
     * 1.0 / MAX(COALESCE(reread.text_bytes, 0), 1)";
const FILE_WITH_ITS_READS: &str = "file_read AS (
    SELECT read.path,
           COUNT(DISTINCT read.agent_id) AS agents_that_read_it,
           COUNT(*) AS reads,
           SUM(COALESCE(piece.carried_tokens, 0) / read.files_read_by_the_call) AS result_tokens,
           SUM(COALESCE(piece.carried_tokens, 0) / read.files_read_by_the_call
               * COALESCE(reread.passage_bytes_another_agent_read, 0) * 1.0 / MAX(COALESCE(reread.text_bytes, 0), 1)) AS passage_tokens_another_agent_read,
           SUM(COALESCE(piece.carried_tokens, 0) / read.files_read_by_the_call
               * COALESCE(reread.passage_bytes_another_agent_wrote, 0) * 1.0 / MAX(COALESCE(reread.text_bytes, 0), 1)) AS passage_tokens_another_agent_wrote
    FROM (
        SELECT touch.path, touch.agent_id, touch.tool_call_id,
               (SELECT COUNT(*) FROM file_touch AS beside
                WHERE beside.tool_call_id = touch.tool_call_id AND beside.was_changed = 0) AS files_read_by_the_call
        FROM file_touch AS touch
        WHERE touch.session_id = ?1 AND touch.was_changed = 0
    ) AS read
    LEFT JOIN context_piece AS piece ON piece.tool_call_id = read.tool_call_id AND piece.kind = 'tool result'
    LEFT JOIN result_reread AS reread ON reread.tool_call_id = read.tool_call_id
    GROUP BY read.path
)";

fn sums_of_what_results_read_again() -> String {
    format!(
        "SUM(piece.carried_tokens) AS result_tokens,
         SUM(piece.carried_tokens * {SHARE_OF_A_RESULT_STILL_IN_CONTEXT}) AS passage_tokens_still_in_context,
         SUM(piece.carried_tokens * {SHARE_OF_A_RESULT_FROM_AN_EARLIER_CONTEXT}) AS passage_tokens_from_an_earlier_context,
         SUM(piece.carried_tokens * {SHARE_OF_A_RESULT_ANOTHER_AGENT_READ}) AS passage_tokens_another_agent_read,
         SUM(piece.carried_tokens * {SHARE_OF_A_RESULT_ANOTHER_AGENT_WROTE}) AS passage_tokens_another_agent_wrote,
         SUM(piece.carried_tokens * {SHARE_OF_A_RESULT_WHOSE_LINES_WERE_SEEN_BEFORE}) AS line_tokens_seen_before"
    )
}

pub struct Accounts {
    connection: Connection,
}

impl Accounts {
    pub fn open(store_path: &Path) -> Result<Accounts, String> {
        Connection::open_with_flags(store_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map(|connection| Accounts { connection })
            .map_err(|error| {
                format!(
                    "{} cannot be opened for reading: {error}",
                    store_path.display()
                )
            })
    }

    pub fn overview(&self) -> Result<Value, String> {
        let totals = self.one_row(
            "SELECT
                (SELECT COUNT(*) FROM session) AS sessions,
                (SELECT COUNT(*) FROM agent WHERE is_main_thread = 0) AS subagents,
                (SELECT COUNT(*) FROM session WHERE harness_cost_usd IS NOT NULL) AS sessions_with_a_harness_cost,
                (SELECT SUM(harness_cost_usd) FROM session) AS harness_cost_usd,
                COUNT(*) AS requests,
                COALESCE(SUM(input_tokens), 0) AS input_tokens,
                COALESCE(SUM(output_tokens), 0) AS output_tokens,
                COALESCE(SUM(cache_write_tokens), 0) AS cache_write_tokens,
                COALESCE(SUM(cache_read_tokens), 0) AS cache_read_tokens
             FROM request",
            [],
        )?;
        let sessions = self.rows(
            "SELECT
                session.session_id,
                session.project_folder,
                session.working_directory,
                COALESCE(session.custom_title, session.generated_title) AS title,
                session.first_record_ms,
                session.last_record_ms,
                session.harness_cost_usd,
                COALESCE(spend.requests, 0) AS requests,
                COALESCE(spend.input_tokens, 0) AS input_tokens,
                COALESCE(spend.output_tokens, 0) AS output_tokens,
                COALESCE(spend.cache_write_tokens, 0) AS cache_write_tokens,
                COALESCE(spend.cache_read_tokens, 0) AS cache_read_tokens,
                COALESCE(helpers.subagents, 0) AS subagents
             FROM session
             LEFT JOIN (
                SELECT session_id, COUNT(*) AS requests, SUM(input_tokens) AS input_tokens,
                       SUM(output_tokens) AS output_tokens, SUM(cache_write_tokens) AS cache_write_tokens,
                       SUM(cache_read_tokens) AS cache_read_tokens
                FROM request GROUP BY session_id
             ) AS spend USING (session_id)
             LEFT JOIN (
                SELECT session_id, COUNT(*) AS subagents FROM agent WHERE is_main_thread = 0 GROUP BY session_id
             ) AS helpers USING (session_id)
             ORDER BY session.last_record_ms DESC",
            [],
        )?;
        let hours = self.rows(&tokens_by_hour_query(""), [])?;
        let roles_squire_replaced = self.rows(
            &format!(
                "WITH {LAUNCH_WHOSE_AGENT_STARTED_AFTER_IT}, launched AS (
                    SELECT launch.launched_session_id AS run_id,
                           (SELECT {role_replaced} FROM linked_launch AS first
                            WHERE first.launched_session_id = launch.launched_session_id
                            {FIRST_LAUNCH_OF_AN_AGENT}) AS role
                    FROM linked_launch AS launch
                    GROUP BY launch.launched_session_id
                 ), run_request AS (
                    SELECT '{LAUNCHED_BY_THE_AGENT_TOOL}' AS launcher,
                           agent.agent_type AS role,
                           agent.agent_id AS run_id,
                           request.first_entry_ms,
                           request.input_tokens + request.cache_write_tokens + request.cache_read_tokens AS context_tokens,
                           request.input_tokens + request.output_tokens + request.cache_write_tokens + request.cache_read_tokens AS tokens
                    FROM agent JOIN request ON request.agent_id = agent.agent_id
                    WHERE agent.is_main_thread = 0 AND agent.agent_type IN ({roles})
                    UNION ALL
                    SELECT '{SQUIRE}',
                           launched.role,
                           launched.run_id,
                           request.first_entry_ms,
                           request.input_tokens + request.cache_write_tokens + request.cache_read_tokens,
                           request.input_tokens + request.output_tokens + request.cache_write_tokens + request.cache_read_tokens
                    FROM launched JOIN request ON request.session_id = launched.run_id
                    WHERE launched.role IN ({roles})
                 ), ranked AS (
                    SELECT *, ROW_NUMBER() OVER (PARTITION BY launcher, run_id ORDER BY first_entry_ms) AS position
                    FROM run_request
                 ), run AS (
                    SELECT launcher, role, run_id,
                           COUNT(*) AS requests,
                           SUM(tokens) AS tokens,
                           MAX(CASE WHEN position = 1 THEN context_tokens END) AS starting_context_tokens,
                           MIN(first_entry_ms) AS started_ms
                    FROM ranked GROUP BY launcher, run_id
                 )
                 SELECT role, launcher,
                        COUNT(*) AS agents,
                        SUM(requests) AS requests,
                        SUM(tokens) AS tokens,
                        AVG(starting_context_tokens) AS average_starting_context_tokens,
                        MIN(started_ms) AS first_agent_ms,
                        MAX(started_ms) AS last_agent_ms
                 FROM run
                 GROUP BY role, launcher",
                SQUIRE = SQUIRE_LAUNCHER,
                role_replaced = agent_tool_role_a_squire_kind_replaced("first.kind"),
                roles = agent_tool_roles_squire_replaced()
                    .iter()
                    .map(|role| format!("'{role}'"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            [],
        )?;
        let squire_kinds_by_role: Vec<Value> = agent_tool_roles_squire_replaced()
            .into_iter()
            .map(|role| {
                let squire_kinds: Vec<&str> = SQUIRE_KIND_AND_THE_AGENT_TOOL_ROLE_IT_REPLACED
                    .iter()
                    .filter(|(_, replaced_role)| *replaced_role == role)
                    .map(|(squire_kind, _)| *squire_kind)
                    .collect();
                json!({ "role": role, "squire_kinds": squire_kinds })
            })
            .collect();
        Ok(json!({
            "totals": totals,
            "sessions": sessions,
            "hours": hours,
            "roles_squire_replaced": roles_squire_replaced,
            "squire_kinds_by_role": squire_kinds_by_role,
        }))
    }

    pub fn list_price_usd_of_a_session(&self, session_id: &str) -> Result<Option<f64>, String> {
        self.connection
            .query_row(
                &format!(
                    "WITH {list_price}
                     SELECT CASE WHEN COUNT(*) > 0 AND COUNT(*) = COUNT(list_price.model)
                                 THEN SUM({COST_OF_A_REQUEST_AT_LIST_PRICES}) END
                     FROM request
                     LEFT JOIN list_price ON list_price.model = request.model
                     WHERE request.session_id = ?1",
                    list_price = list_price_as_a_query_table()
                ),
                params![session_id],
                |row| row.get::<_, Option<f64>>(0),
            )
            .map_err(describe_failure)
    }

    pub fn session(&self, session_id: &str) -> Result<Option<Value>, String> {
        let Some(session) = self.optional_row(
            "SELECT session_id, project_folder, custom_title, generated_title, working_directory,
                    first_record_ms, last_record_ms, harness_cost_usd, harness_total_duration_ms,
                    harness_model_duration_ms, harness_tool_duration_ms
             FROM session WHERE session_id = ?1",
            params![session_id],
        )?
        else {
            return Ok(None);
        };
        let agents = self.rows(
            &format!(
                "WITH {list_price}
                 SELECT
                    agent.agent_id,
                    agent.is_main_thread,
                    agent.agent_type,
                    agent.description,
                    agent.requested_model,
                    agent.effort,
                    COUNT(request.message_id) AS requests,
                    COALESCE(SUM(request.input_tokens), 0) AS input_tokens,
                    COALESCE(SUM(request.output_tokens), 0) AS output_tokens,
                    COALESCE(SUM(request.cache_write_tokens), 0) AS cache_write_tokens,
                    COALESCE(SUM(request.cache_read_tokens), 0) AS cache_read_tokens,
                    COALESCE(MAX(request.input_tokens + request.cache_write_tokens + request.cache_read_tokens), 0) AS largest_context_tokens,
                    MIN(request.first_entry_ms) AS first_request_ms,
                    MAX(request.last_entry_ms) AS last_request_ms,
                    COALESCE(SUM(request.last_entry_ms - request_attempt.started_ms), 0) AS model_ms,
                    COUNT(request.message_id) - COUNT(list_price.model) AS requests_on_a_model_with_no_list_price,
                    SUM({COST_OF_A_REQUEST_AT_LIST_PRICES}) AS list_price_usd_of_the_priced_requests
                 FROM agent
                 LEFT JOIN request ON request.agent_id = agent.agent_id
                 LEFT JOIN request_attempt ON request_attempt.request_ref = request.request_ref
                 LEFT JOIN list_price ON list_price.model = request.model
                 WHERE agent.session_id = ?1
                 GROUP BY agent.agent_id
                 ORDER BY SUM(request.input_tokens + request.output_tokens + request.cache_write_tokens + request.cache_read_tokens) DESC",
                list_price = list_price_as_a_query_table()
            ),
            params![session_id],
        )?;
        let launched_agents = self.rows(
            &format!(
                "WITH {list_price}, {LAUNCH_WHOSE_AGENT_STARTED_AFTER_IT},
                 launched AS (
                    SELECT launch.launched_session_id,
                           (SELECT {kind_named_today} FROM linked_launch AS first
                            WHERE first.session_id = ?1 AND first.launched_session_id = launch.launched_session_id
                            {FIRST_LAUNCH_OF_AN_AGENT}) AS kind,
                           (SELECT first.description FROM linked_launch AS first
                            WHERE first.session_id = ?1 AND first.launched_session_id = launch.launched_session_id
                            {FIRST_LAUNCH_OF_AN_AGENT}) AS description,
                           COUNT(*) AS launches,
                           MIN(launch.launched_ms) AS launched_ms
                    FROM linked_launch AS launch
                    WHERE launch.session_id = ?1
                    GROUP BY launch.launched_session_id
                 )
                 SELECT
                    launched.launched_session_id,
                    launched.kind,
                    launched.description,
                    launched.launches,
                    launched.launched_ms,
                    COUNT(request.message_id) AS requests,
                    COALESCE(SUM(request.input_tokens), 0) AS input_tokens,
                    COALESCE(SUM(request.output_tokens), 0) AS output_tokens,
                    COALESCE(SUM(request.cache_write_tokens), 0) AS cache_write_tokens,
                    COALESCE(SUM(request.cache_read_tokens), 0) AS cache_read_tokens,
                    COALESCE(MAX(request.input_tokens + request.cache_write_tokens + request.cache_read_tokens), 0) AS largest_context_tokens,
                    COUNT(request.message_id) - COUNT(list_price.model) AS requests_on_a_model_with_no_list_price,
                    SUM({COST_OF_A_REQUEST_AT_LIST_PRICES}) AS list_price_usd_of_the_priced_requests
                 FROM launched
                 LEFT JOIN request ON request.session_id = launched.launched_session_id
                 LEFT JOIN list_price ON list_price.model = request.model
                 GROUP BY launched.launched_session_id
                 ORDER BY SUM(request.input_tokens + request.output_tokens + request.cache_write_tokens + request.cache_read_tokens) DESC",
                list_price = list_price_as_a_query_table(),
                kind_named_today = squire_kind_as_named_today("first.kind")
            ),
            params![session_id],
        )?;
        let launched_by = self.optional_row(
            &format!(
                "WITH {LAUNCH_WHOSE_AGENT_STARTED_AFTER_IT}
                 SELECT first.session_id AS launching_session_id,
                        COALESCE(session.custom_title, session.generated_title) AS launching_session_title,
                        first.launcher,
                        {kind_named_today} AS kind
                 FROM linked_launch AS first
                 LEFT JOIN session ON session.session_id = first.session_id
                 WHERE first.launched_session_id = ?1
                 {FIRST_LAUNCH_OF_AN_AGENT}",
                kind_named_today = squire_kind_as_named_today("first.kind")
            ),
            params![session_id],
        )?;
        let tools = self.rows(
            &format!(
                "SELECT
                    tool_call.tool_name,
                    tool_call.tool_name IN {TOOLS_THAT_WAIT_ON_THE_PERSON} AS waits_on_the_person,
                    COUNT(*) AS calls,
                    SUM(agent.is_main_thread) AS main_thread_calls,
                    COALESCE(SUM(tool_call.returned_ms - tool_call.called_ms), 0) AS waited_ms,
                    COALESCE(SUM(tool_call.input_json_bytes), 0) AS input_json_bytes,
                    COALESCE(SUM(tool_call.result_json_bytes), 0) AS result_json_bytes,
                    COALESCE(SUM(tool_call.is_error), 0) AS errors,
                    SUM(tool_call.returned_ms IS NULL) AS calls_without_a_result
                 FROM tool_call JOIN agent USING (agent_id)
                 WHERE tool_call.session_id = ?1
                 GROUP BY tool_call.tool_name
                 ORDER BY calls DESC"
            ),
            params![session_id],
        )?;
        let time = self.one_row(
            &format!(
                "SELECT
                    (SELECT COALESCE(SUM(request.last_entry_ms - request_attempt.started_ms), 0)
                     FROM request JOIN request_attempt USING (request_ref)
                     WHERE request.session_id = ?1 AND request.agent_id = ?1) AS main_thread_model_ms,
                    (SELECT COALESCE(SUM(request.last_entry_ms - request_attempt.started_ms), 0)
                     FROM request JOIN request_attempt USING (request_ref)
                     WHERE request.session_id = ?1 AND request.agent_id <> ?1) AS subagent_model_ms,
                    (SELECT COALESCE(SUM(returned_ms - called_ms), 0) FROM tool_call
                     WHERE agent_id = ?1 AND tool_name NOT IN {TOOLS_THAT_WAIT_ON_THE_PERSON}) AS main_thread_tool_ms,
                    (SELECT COALESCE(SUM(returned_ms - called_ms), 0) FROM tool_call
                     WHERE agent_id = ?1 AND tool_name IN {TOOLS_THAT_WAIT_ON_THE_PERSON}) AS main_thread_waiting_on_the_person_ms,
                    (SELECT COALESCE(SUM(duration_ms), 0) FROM compaction WHERE agent_id = ?1) AS main_thread_compaction_ms,
                    (SELECT COUNT(*) FROM request_attempt WHERE session_id = ?1) AS request_attempts,
                    (SELECT COUNT(*) FROM request WHERE session_id = ?1) AS requests,
                    (SELECT COUNT(*) FROM prompt WHERE agent_id = ?1 AND is_meta = 0 AND is_compact_summary = 0) AS main_thread_prompts"
            ),
            params![session_id],
        )?;
        let main_thread_requests = self.columns(
            "SELECT first_entry_ms, input_tokens + cache_write_tokens + cache_read_tokens AS context_tokens, output_tokens
             FROM request WHERE agent_id = ?1 ORDER BY first_entry_ms",
            params![session_id],
        )?;
        let compactions = self.rows(
            "SELECT at_ms, trigger_kind, tokens_before, tokens_after, duration_ms
             FROM compaction WHERE agent_id = ?1 ORDER BY at_ms",
            params![session_id],
        )?;
        let hours = self.rows(
            &tokens_by_hour_query("WHERE request.session_id = ?1"),
            params![session_id],
        )?;
        let tokens_by_kind = self.rows(
            "SELECT kind, COUNT(*) AS pieces,
                    SUM(carried_tokens) AS carried_tokens,
                    SUM(output_tokens) AS output_tokens,
                    SUM(CASE WHEN agent_id = ?1 THEN carried_tokens + output_tokens ELSE 0 END) AS main_thread_tokens
             FROM context_piece WHERE session_id = ?1
             GROUP BY kind
             ORDER BY SUM(carried_tokens + output_tokens) DESC",
            params![session_id],
        )?;
        let tokens_by_tool = self.rows(
            "WITH own AS (
                SELECT tool_name,
                       SUM(CASE WHEN kind = 'tool result' THEN carried_tokens ELSE 0 END) AS result_tokens,
                       SUM(CASE WHEN kind = 'tool input' THEN carried_tokens + output_tokens ELSE 0 END) AS input_tokens
                FROM context_piece WHERE session_id = ?1 AND tool_name IS NOT NULL GROUP BY tool_name
             ), called AS (
                SELECT tool_name, COUNT(*) AS calls FROM tool_call WHERE session_id = ?1 GROUP BY tool_name
             ), round AS (
                SELECT result_read_by_message_id AS message_id, COUNT(*) AS calls_in_round
                FROM tool_call WHERE session_id = ?1 AND result_read_by_message_id IS NOT NULL
                GROUP BY result_read_by_message_id
             ), triggered AS (
                SELECT tool_call.tool_name,
                       SUM((request.input_tokens + request.cache_write_tokens + request.cache_read_tokens + request.output_tokens) * 1.0 / round.calls_in_round) AS triggered_tokens,
                       SUM(1.0 / round.calls_in_round) AS triggered_requests
                FROM tool_call
                JOIN round ON round.message_id = tool_call.result_read_by_message_id
                JOIN request ON request.message_id = tool_call.result_read_by_message_id
                WHERE tool_call.session_id = ?1
                GROUP BY tool_call.tool_name
             )
             SELECT called.tool_name, called.calls,
                    COALESCE(own.result_tokens, 0) AS result_tokens,
                    COALESCE(own.input_tokens, 0) AS input_tokens,
                    COALESCE(triggered.triggered_tokens, 0) AS triggered_tokens,
                    COALESCE(triggered.triggered_requests, 0) AS triggered_requests
             FROM called LEFT JOIN own USING (tool_name) LEFT JOIN triggered USING (tool_name)
             ORDER BY COALESCE(own.result_tokens, 0) + COALESCE(own.input_tokens, 0) DESC",
            params![session_id],
        )?;
        let bash_by_command = self.rows(
            &format!("WITH call AS (
                SELECT tool_call_id,
                       SUM(CASE WHEN kind = 'tool result' THEN carried_tokens ELSE 0 END) AS result_tokens,
                       SUM(CASE WHEN kind = 'tool result' THEN entered_tokens ELSE 0 END) AS result_entered_tokens,
                       SUM(CASE WHEN kind = 'tool input' THEN carried_tokens + output_tokens ELSE 0 END) AS input_tokens
                FROM context_piece
                WHERE session_id = ?1 AND tool_name = 'Bash'
                GROUP BY tool_call_id
             ), ran AS (
                SELECT tool_call_id, program, subcommand,
                       program || COALESCE(' ' || subcommand, '') AS command,
                       COUNT(*) OVER (PARTITION BY tool_call_id) AS programs_in_call
                FROM bash_program WHERE session_id = ?1
                UNION ALL
                SELECT tool_call_id, '{BASH_CALL_THAT_RAN_NO_PROGRAM}', NULL, '{BASH_CALL_THAT_RAN_NO_PROGRAM}', 1
                FROM tool_call
                WHERE session_id = ?1 AND tool_name = 'Bash'
                  AND NOT EXISTS (SELECT 1 FROM bash_program WHERE bash_program.tool_call_id = tool_call.tool_call_id)
             ), alone AS (
                SELECT ran.command, AVG(call.result_entered_tokens) AS average_result_alone
                FROM ran JOIN call USING (tool_call_id)
                WHERE ran.programs_in_call = 1
                GROUP BY ran.command
             ), any_program_alone AS (
                SELECT AVG(call.result_entered_tokens) AS average_result_alone
                FROM ran JOIN call USING (tool_call_id)
                WHERE ran.programs_in_call = 1
             ), program_called AS (
                SELECT program, COUNT(DISTINCT tool_call_id) AS program_calls FROM ran GROUP BY program
             ), weighed AS (
                SELECT ran.*,
                       COALESCE(alone.average_result_alone, any_program_alone.average_result_alone, 1.0) AS typical_result
                FROM ran LEFT JOIN alone USING (command) CROSS JOIN any_program_alone
             ), shared AS (
                SELECT weighed.*, SUM(typical_result) OVER (PARTITION BY tool_call_id) AS typical_result_of_the_call
                FROM weighed
             )
             SELECT shared.command, shared.program, shared.subcommand,
                    COUNT(*) AS calls,
                    MAX(program_called.program_calls) AS program_calls,
                    SUM(shared.programs_in_call = 1 AND call.tool_call_id IS NOT NULL) AS calls_alone,
                    COALESCE(SUM(CASE WHEN shared.programs_in_call = 1 THEN call.result_entered_tokens END), 0) AS result_entered_alone_tokens,
                    SUM(COALESCE(call.result_tokens, 0) * CASE
                        WHEN shared.typical_result_of_the_call > 0 THEN shared.typical_result / shared.typical_result_of_the_call
                        ELSE 1.0 / shared.programs_in_call END) AS command_result_tokens,
                    SUM(COALESCE(call.input_tokens, 0) / shared.programs_in_call) AS command_input_tokens
             FROM shared LEFT JOIN call USING (tool_call_id) JOIN program_called USING (program)
             GROUP BY shared.command
             ORDER BY command_result_tokens + command_input_tokens DESC"),
            params![session_id],
        )?;
        let attachments = self.rows(
            "SELECT detail AS attachment_kind, COUNT(*) AS times,
                    SUM(carried_tokens) AS carried_tokens,
                    AVG(entered_tokens) AS average_entered_tokens
             FROM context_piece WHERE session_id = ?1 AND kind = 'attachment'
             GROUP BY detail ORDER BY SUM(carried_tokens) DESC LIMIT 12",
            params![session_id],
        )?;
        let mut costliest_tool_calls = self.rows(
            "SELECT context_piece.tool_call_id, context_piece.tool_name,
                    agent.is_main_thread, agent.description AS agent_description,
                    SUM(context_piece.carried_tokens + context_piece.output_tokens) AS tokens,
                    SUM(context_piece.entered_tokens) AS entered_tokens,
                    MAX(context_piece.requests_carried) AS requests_carried,
                    tool_call.called_ms,
                    transcript_file.path AS transcript_path,
                    tool_call.call_byte_offset
             FROM context_piece
             JOIN agent USING (agent_id)
             JOIN tool_call USING (tool_call_id)
             JOIN transcript_file ON transcript_file.transcript_file_id = tool_call.transcript_file_id
             WHERE context_piece.session_id = ?1 AND context_piece.tool_call_id IS NOT NULL
             GROUP BY context_piece.tool_call_id
             ORDER BY tokens DESC LIMIT 25",
            params![session_id],
        )?;
        for costly_tool_call in &mut costliest_tool_calls {
            say_what_the_tool_call_did(costly_tool_call);
        }
        let attribution_check = self.one_row(
            "SELECT COUNT(*) AS agents, SUM(contexts) AS contexts,
                    SUM(prompt_tokens) AS prompt_tokens, SUM(attributed_prompt_tokens) AS attributed_prompt_tokens,
                    SUM(output_tokens) AS output_tokens, SUM(attributed_output_tokens) AS attributed_output_tokens,
                    SUM(shrinks_without_a_compaction) AS shrinks_without_a_compaction,
                    SUM(growths_with_nothing_recorded) AS growths_with_nothing_recorded
             FROM attribution_check WHERE session_id = ?1",
            params![session_id],
        )?;
        Ok(Some(json!({
            "session": session,
            "agents": agents,
            "launched_agents": launched_agents,
            "launched_by": launched_by,
            "tools": tools,
            "time": time,
            "main_thread_requests": main_thread_requests,
            "compactions": compactions,
            "hours": hours,
            "tokens_by_kind": tokens_by_kind,
            "tokens_by_tool": tokens_by_tool,
            "bash_by_command": bash_by_command,
            "what_was_read": self.what_was_read(session_id)?,
            "attachments": attachments,
            "costliest_tool_calls": costliest_tool_calls,
            "attribution_check": attribution_check,
        })))
    }

    fn what_was_read(&self, session_id: &str) -> Result<Value, String> {
        let sums_of_what_results_read_again = sums_of_what_results_read_again();
        let by_tool = self.rows(
            &format!(
                "SELECT CASE
                            WHEN piece.tool_name = 'Read' THEN 'Read'
                            WHEN piece.tool_name = 'Bash' AND EXISTS (
                                SELECT 1 FROM file_touch
                                WHERE file_touch.tool_call_id = piece.tool_call_id AND file_touch.was_changed = 0
                            ) THEN 'Bash, reading a named file'
                            WHEN piece.tool_name IN ('Grep', 'Glob') THEN 'Grep and Glob'
                            WHEN piece.tool_name = 'Bash' THEN 'Bash, everything else'
                            ELSE 'Every other tool'
                        END AS read_through,
                        COUNT(*) AS results,
                        {sums_of_what_results_read_again}
                 FROM context_piece AS piece
                 LEFT JOIN result_reread AS reread ON reread.tool_call_id = piece.tool_call_id
                 WHERE piece.session_id = ?1 AND piece.kind = 'tool result' AND piece.tool_call_id IS NOT NULL
                 GROUP BY read_through
                 ORDER BY result_tokens DESC"
            ),
            params![session_id],
        )?;
        let by_whether_the_agent_changed_the_file = self.rows(
            &format!(
                "SELECT read_call.agent_changed_a_file_it_read,
                        COUNT(*) AS results,
                        {sums_of_what_results_read_again}
                 FROM (
                    SELECT touch.tool_call_id,
                           MAX(EXISTS (
                               SELECT 1 FROM file_touch AS change
                               WHERE change.session_id = ?1 AND change.path = touch.path
                                 AND change.agent_id = touch.agent_id AND change.was_changed = 1
                           )) AS agent_changed_a_file_it_read
                    FROM file_touch AS touch
                    WHERE touch.session_id = ?1 AND touch.was_changed = 0
                    GROUP BY touch.tool_call_id
                 ) AS read_call
                 JOIN context_piece AS piece ON piece.tool_call_id = read_call.tool_call_id AND piece.kind = 'tool result'
                 LEFT JOIN result_reread AS reread ON reread.tool_call_id = piece.tool_call_id
                 GROUP BY read_call.agent_changed_a_file_it_read
                 ORDER BY result_tokens DESC"
            ),
            params![session_id],
        )?;
        let files_by_agents_that_read_them = self.rows(
            &format!(
                "WITH {FILE_WITH_ITS_READS}
                 SELECT MIN(agents_that_read_it, {MOST_AGENTS_COUNTED_APART}) AS agents_that_read_it,
                        COUNT(*) AS files, SUM(reads) AS reads, SUM(result_tokens) AS result_tokens,
                        SUM(passage_tokens_another_agent_read) AS passage_tokens_another_agent_read,
                        SUM(passage_tokens_another_agent_wrote) AS passage_tokens_another_agent_wrote
                 FROM file_read
                 GROUP BY MIN(agents_that_read_it, {MOST_AGENTS_COUNTED_APART})
                 ORDER BY 1"
            ),
            params![session_id],
        )?;
        let costliest_files = self.rows(
            &format!(
                "WITH {FILE_WITH_ITS_READS}
                 SELECT file_read.*,
                        (SELECT COUNT(*) FROM file_touch
                         WHERE file_touch.session_id = ?1 AND file_touch.path = file_read.path
                           AND file_touch.was_changed = 1) AS changes
                 FROM file_read
                 ORDER BY result_tokens DESC LIMIT {COSTLIEST_FILES_LISTED}"
            ),
            params![session_id],
        )?;
        Ok(json!({
            "by_tool": by_tool,
            "by_whether_the_agent_changed_the_file": by_whether_the_agent_changed_the_file,
            "files_by_agents_that_read_them": files_by_agents_that_read_them,
            "costliest_files": costliest_files,
        }))
    }

    fn rows(&self, query: &str, query_params: impl Params) -> Result<Vec<Value>, String> {
        let mut statement = self.connection.prepare(query).map_err(describe_failure)?;
        let column_names = column_names_of(&statement);
        let rows = statement
            .query_map(query_params, |row| row_as_object(&column_names, row))
            .map_err(describe_failure)?;
        rows.collect::<rusqlite::Result<Vec<Value>>>()
            .map_err(describe_failure)
    }

    fn columns(&self, query: &str, query_params: impl Params) -> Result<Value, String> {
        let mut statement = self.connection.prepare(query).map_err(describe_failure)?;
        let column_names = column_names_of(&statement);
        let mut values_by_column: Vec<Vec<Value>> = vec![Vec::new(); column_names.len()];
        let mut rows = statement.query(query_params).map_err(describe_failure)?;
        while let Some(row) = rows.next().map_err(describe_failure)? {
            for (column_position, column_values) in values_by_column.iter_mut().enumerate() {
                column_values.push(json_value(
                    row.get(column_position).map_err(describe_failure)?,
                ));
            }
        }
        Ok(Value::Object(
            column_names
                .into_iter()
                .zip(values_by_column.into_iter().map(Value::Array))
                .collect(),
        ))
    }

    fn one_row(&self, query: &str, query_params: impl Params) -> Result<Value, String> {
        self.optional_row(query, query_params)
            .map(|row| row.unwrap_or(Value::Null))
    }

    fn optional_row(
        &self,
        query: &str,
        query_params: impl Params,
    ) -> Result<Option<Value>, String> {
        let mut statement = self.connection.prepare(query).map_err(describe_failure)?;
        let column_names = column_names_of(&statement);
        statement
            .query_row(query_params, |row| row_as_object(&column_names, row))
            .optional()
            .map_err(describe_failure)
    }
}

fn column_names_of(statement: &Statement) -> Vec<String> {
    statement.column_names().map(str::to_owned).collect()
}

fn row_as_object(column_names: &[String], row: &Row) -> rusqlite::Result<Value> {
    let mut object = Map::with_capacity(column_names.len());
    for (column_position, column_name) in column_names.iter().enumerate() {
        object.insert(column_name.clone(), json_value(row.get(column_position)?));
    }
    Ok(Value::Object(object))
}

fn say_what_the_tool_call_did(costly_tool_call: &mut Value) {
    let Some(fields) = costly_tool_call.as_object_mut() else {
        return;
    };
    let transcript_path = fields.remove("transcript_path");
    let call_byte_offset = fields.remove("call_byte_offset");
    let what_it_did = match (
        transcript_path.as_ref().and_then(Value::as_str),
        call_byte_offset.as_ref().and_then(Value::as_u64),
        fields.get("tool_call_id").and_then(Value::as_str),
    ) {
        (Some(transcript_path), Some(call_byte_offset), Some(tool_call_id)) => {
            what_a_tool_call_did(Path::new(transcript_path), call_byte_offset, tool_call_id)
        }
        _ => None,
    };
    fields.insert(
        "what_it_did".to_owned(),
        what_it_did.map_or(Value::Null, Value::String),
    );
}

fn squire_kind_as_named_today(kind_column: &str) -> String {
    let renames: String = SQUIRE_KINDS_BY_THEIR_NAME_TODAY
        .iter()
        .map(|(name_then, name_today)| format!(" WHEN '{name_then}' THEN '{name_today}'"))
        .collect();
    format!("CASE {kind_column}{renames} ELSE {kind_column} END")
}

fn agent_tool_role_a_squire_kind_replaced(kind_column: &str) -> String {
    let kind_named_today = squire_kind_as_named_today(kind_column);
    let replacements: String = SQUIRE_KIND_AND_THE_AGENT_TOOL_ROLE_IT_REPLACED
        .iter()
        .map(|(squire_kind, replaced_role)| format!(" WHEN '{squire_kind}' THEN '{replaced_role}'"))
        .collect();
    format!("CASE {kind_named_today}{replacements} END")
}

fn agent_tool_roles_squire_replaced() -> Vec<&'static str> {
    let mut roles: Vec<&str> = Vec::new();
    for (_, replaced_role) in SQUIRE_KIND_AND_THE_AGENT_TOOL_ROLE_IT_REPLACED {
        if !roles.contains(&replaced_role) {
            roles.push(replaced_role);
        }
    }
    roles
}

fn tokens_by_hour_query(request_filter: &str) -> String {
    format!(
        "SELECT
            request.first_entry_ms / {MILLISECONDS_PER_HOUR} AS hours_since_1970,
            SUM(CASE WHEN agent.is_main_thread = 1 THEN 1 ELSE 0 END) AS main_thread_requests,
            SUM(CASE WHEN agent.is_main_thread = 0 THEN 1 ELSE 0 END) AS subagent_requests,
            SUM(CASE WHEN agent.is_main_thread = 1 THEN request.input_tokens + request.output_tokens + request.cache_write_tokens + request.cache_read_tokens ELSE 0 END) AS main_thread_tokens,
            SUM(CASE WHEN agent.is_main_thread = 0 THEN request.input_tokens + request.output_tokens + request.cache_write_tokens + request.cache_read_tokens ELSE 0 END) AS subagent_tokens
         FROM request JOIN agent USING (agent_id)
         {request_filter}
         GROUP BY hours_since_1970
         ORDER BY hours_since_1970"
    )
}

fn json_value(sqlite_value: SqliteValue) -> Value {
    match sqlite_value {
        SqliteValue::Null => Value::Null,
        SqliteValue::Integer(integer) => Value::Number(integer.into()),
        SqliteValue::Real(real) => Number::from_f64(real).map_or(Value::Null, Value::Number),
        SqliteValue::Text(text) => Value::String(text),
        SqliteValue::Blob(_) => Value::Null,
    }
}

fn describe_failure(error: rusqlite::Error) -> String {
    format!("the store could not answer a question: {error}")
}
