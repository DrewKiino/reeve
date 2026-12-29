use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection};

use crate::common::store::Store;

const LONGEST_WAIT_FOR_A_LAUNCHED_SESSION_MS: i64 = 10 * 60 * 1000;
const MOST_LAUNCHES_ABOVE_AN_AGENT: usize = 64;

struct KnownAgent {
    agent_id: String,
    session_id: String,
    is_main_thread: bool,
    kind: Option<String>,
    title: Option<String>,
    launched_by: Option<String>,
    was_launched: bool,
    first_ms: Option<i64>,
    last_ms: Option<i64>,
}

pub fn settle_agent_runs(
    store: &Store,
    agents_with_new_lines: &HashSet<String>,
) -> Result<(), String> {
    store.begin()?;
    match write_agent_runs(store.connection(), agents_with_new_lines) {
        Ok(()) => store.commit(),
        Err(failure) => {
            store.roll_back();
            Err(format!(
                "the store failed while settling its agent runs: {failure}"
            ))
        }
    }
}

fn write_agent_runs(
    connection: &Connection,
    agents_with_new_lines: &HashSet<String>,
) -> rusqlite::Result<()> {
    let known_agents = known_agents(connection)?;
    let launcher_of: HashMap<&str, &str> = known_agents
        .iter()
        .filter_map(|agent| Some((agent.agent_id.as_str(), agent.launched_by.as_deref()?)))
        .collect();
    let session_of: HashMap<&str, &str> = known_agents
        .iter()
        .map(|agent| (agent.agent_id.as_str(), agent.session_id.as_str()))
        .collect();
    for agent in &known_agents {
        let mut top_agent = agent.agent_id.as_str();
        for _ in 0..MOST_LAUNCHES_ABOVE_AN_AGENT {
            match launcher_of.get(top_agent) {
                Some(launcher) => top_agent = launcher,
                None => break,
            }
        }
        let main_session = session_of.get(top_agent).copied().unwrap_or(top_agent);
        let was_known_as_launched: Option<bool> = connection
            .prepare_cached("SELECT was_launched FROM agent_run WHERE agent_id = ?1")?
            .query_map(params![agent.agent_id], |row| row.get(0))?
            .next()
            .transpose()?;
        if agent.was_launched && was_known_as_launched != Some(true) {
            connection
                .prepare_cached(
                    "UPDATE message SET author = CASE author WHEN 'person' THEN 'launcher' ELSE 'agent' END
                     WHERE agent_id = ?1 AND (author = 'session' OR author = 'person'
                         AND NOT EXISTS (SELECT 1 FROM session WHERE session_id = message.session_id AND was_typed_into = 1))",
                )?
                .execute(params![agent.agent_id])?;
        }
        connection
            .prepare_cached(
                "INSERT INTO agent_run (agent_id, session_id, launched_by, main_session, was_launched, kind, title, first_ms, last_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(agent_id) DO UPDATE SET
                 launched_by = excluded.launched_by, main_session = excluded.main_session,
                 was_launched = excluded.was_launched, kind = excluded.kind, title = excluded.title,
                 first_ms = excluded.first_ms, last_ms = excluded.last_ms",
            )?
            .execute(params![
                agent.agent_id,
                agent.session_id,
                agent.launched_by,
                main_session,
                agent.was_launched,
                agent.kind,
                agent.title,
                agent.first_ms,
                agent.last_ms
            ])?;
        if agents_with_new_lines.contains(&agent.agent_id) || was_known_as_launched.is_none() {
            write_what_only_its_lines_tell(connection, agent)?;
        }
    }
    Ok(())
}

fn write_what_only_its_lines_tell(
    connection: &Connection,
    agent: &KnownAgent,
) -> rusqlite::Result<()> {
    connection
        .prepare_cached(
            "UPDATE agent_run SET
             active_minutes = (SELECT COUNT(DISTINCT minute) FROM (
                 SELECT at_ms / 60000 AS minute FROM message WHERE agent_id = ?1 AND author IN ('session', 'agent')
                 UNION SELECT called_ms / 60000 FROM tool_call WHERE agent_id = ?1
                 UNION SELECT returned_ms / 60000 FROM tool_call WHERE agent_id = ?1 AND returned_ms IS NOT NULL)),
             folders = (SELECT group_concat(name, ',') FROM (
                 SELECT DISTINCT claude_folder.name AS name FROM transcript_file
                 JOIN claude_folder USING (claude_folder_id)
                 WHERE transcript_file.agent_id = ?1 ORDER BY name))
             WHERE agent_id = ?1",
        )?
        .execute(params![agent.agent_id])?;
    Ok(())
}

fn known_agents(connection: &Connection) -> rusqlite::Result<Vec<KnownAgent>> {
    let mut agents: Vec<KnownAgent> = connection
        .prepare_cached(
            "WITH launch AS (
                 SELECT agent_launch.launched_session_id AS session_id, agent_launch.agent_id AS launched_by,
                        agent_launch.kind, agent_launch.description,
                        ROW_NUMBER() OVER (PARTITION BY agent_launch.launched_session_id ORDER BY agent_launch.launched_ms) AS launch_order
                 FROM agent_launch
                 JOIN session ON session.session_id = agent_launch.launched_session_id
                 LEFT JOIN tool_call ON tool_call.tool_call_id = agent_launch.tool_call_id
                 WHERE agent_launch.continues_an_agent = 0
                   AND agent_launch.session_id <> agent_launch.launched_session_id
                   AND (session.was_typed_into = 0 OR instr(agent_launch.launcher, 'launch_') > 0)
                   AND session.first_record_ms BETWEEN agent_launch.launched_ms
                       AND COALESCE(tool_call.returned_ms, agent_launch.launched_ms) + ?1)
             SELECT agent.agent_id, agent.session_id, agent.is_main_thread,
                    COALESCE(agent.agent_type, launch.kind, squire_run.kind),
                    COALESCE(agent.description, launch.description, squire_run.description, session.custom_title, session.generated_title),
                    CASE WHEN agent.is_main_thread = 1 THEN launch.launched_by
                         ELSE COALESCE(starting_call.agent_id, agent.session_id) END,
                    agent.is_main_thread = 0 OR launch.launched_by IS NOT NULL OR squire_run.session_id IS NOT NULL,
                    CASE WHEN agent.is_main_thread = 1 THEN session.first_record_ms ELSE agent.first_record_ms END,
                    CASE WHEN agent.is_main_thread = 1 THEN session.last_record_ms ELSE agent.last_record_ms END
             FROM agent
             JOIN session ON session.session_id = agent.session_id
             LEFT JOIN launch ON launch.session_id = agent.session_id AND launch.launch_order = 1
             LEFT JOIN squire_run ON squire_run.session_id = agent.session_id
             LEFT JOIN tool_call AS starting_call ON starting_call.tool_call_id = agent.started_by_tool_call_id",
        )?
        .query_map(params![LONGEST_WAIT_FOR_A_LAUNCHED_SESSION_MS], |row| {
            Ok(KnownAgent {
                agent_id: row.get(0)?,
                session_id: row.get(1)?,
                is_main_thread: row.get(2)?,
                kind: row.get(3)?,
                title: row.get(4)?,
                launched_by: row.get(5)?,
                was_launched: row.get(6)?,
                first_ms: row.get(7)?,
                last_ms: row.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    for agent in &mut agents {
        if agent.is_main_thread && !agent.was_launched {
            agent.kind = Some("session".to_owned());
        }
        if agent.launched_by.as_deref() == Some(agent.agent_id.as_str()) {
            agent.launched_by = None;
        }
    }
    Ok(agents)
}
