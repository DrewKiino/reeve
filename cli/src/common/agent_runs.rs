use std::collections::HashSet;

use rusqlite::{params, Connection, OptionalExtension};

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

pub fn settle_agent_runs(store: &Store) -> Result<(), String> {
    store.begin()?;
    match write_agent_runs(store.connection()) {
        Ok(()) => store.commit(),
        Err(failure) => {
            store.roll_back();
            Err(format!(
                "the store failed while settling its agent runs: {failure}"
            ))
        }
    }
}

fn write_agent_runs(connection: &Connection) -> rusqlite::Result<()> {
    let changed_agents = agents_to_settle(connection)?;
    let mut agents_whose_main_session_may_differ = Vec::new();
    for agent in &changed_agents {
        let known_before = run_known_before(connection, &agent.agent_id)?;
        if agent.was_launched && !known_before.as_ref().is_some_and(|run| run.was_launched) {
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
                 VALUES (?1, ?2, ?3, ?2, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(agent_id) DO UPDATE SET
                 launched_by = excluded.launched_by,
                 was_launched = excluded.was_launched, kind = excluded.kind, title = excluded.title,
                 first_ms = excluded.first_ms, last_ms = excluded.last_ms",
            )?
            .execute(params![
                agent.agent_id,
                agent.session_id,
                agent.launched_by,
                agent.was_launched,
                agent.kind,
                agent.title,
                agent.first_ms,
                agent.last_ms
            ])?;
        write_what_only_its_lines_tell(connection, agent)?;
        if known_before.is_none_or(|run| run.launched_by != agent.launched_by) {
            agents_whose_main_session_may_differ.push(agent.agent_id.clone());
        }
    }
    write_main_sessions(connection, agents_whose_main_session_may_differ)?;
    connection.execute("DELETE FROM agent_to_settle", [])?;
    Ok(())
}

struct RunKnownBefore {
    was_launched: bool,
    launched_by: Option<String>,
}

fn run_known_before(
    connection: &Connection,
    agent_id: &str,
) -> rusqlite::Result<Option<RunKnownBefore>> {
    connection
        .prepare_cached("SELECT was_launched, launched_by FROM agent_run WHERE agent_id = ?1")?
        .query_row(params![agent_id], |row| {
            Ok(RunKnownBefore {
                was_launched: row.get(0)?,
                launched_by: row.get(1)?,
            })
        })
        .optional()
}

fn write_main_sessions(
    connection: &Connection,
    mut agents_to_look_at: Vec<String>,
) -> rusqlite::Result<()> {
    let mut agents_looked_at = HashSet::new();
    while let Some(agent_id) = agents_to_look_at.pop() {
        if !agents_looked_at.insert(agent_id.clone()) {
            continue;
        }
        connection
            .prepare_cached("UPDATE agent_run SET main_session = ?2 WHERE agent_id = ?1")?
            .execute(params![agent_id, main_session_of(connection, &agent_id)?])?;
        let agents_it_launched: Vec<String> = connection
            .prepare_cached("SELECT agent_id FROM agent_run WHERE launched_by = ?1")?
            .query_map(params![agent_id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        agents_to_look_at.extend(agents_it_launched);
    }
    Ok(())
}

fn main_session_of(connection: &Connection, agent_id: &str) -> rusqlite::Result<String> {
    let mut top_agent = agent_id.to_owned();
    let mut session_of_the_top_agent = None;
    for _ in 0..=MOST_LAUNCHES_ABOVE_AN_AGENT {
        let run: Option<(String, Option<String>)> = connection
            .prepare_cached("SELECT session_id, launched_by FROM agent_run WHERE agent_id = ?1")?
            .query_row(params![top_agent], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let Some((session_id, launched_by)) = run else {
            return Ok(top_agent);
        };
        session_of_the_top_agent = Some(session_id);
        match launched_by {
            Some(launcher) => top_agent = launcher,
            None => break,
        }
    }
    Ok(session_of_the_top_agent.unwrap_or(top_agent))
}

fn write_what_only_its_lines_tell(
    connection: &Connection,
    agent: &KnownAgent,
) -> rusqlite::Result<()> {
    connection
        .prepare_cached(
            "UPDATE agent_run SET
             active_minutes = (SELECT COUNT(*) FROM active_minute WHERE agent_id = ?1),
             folders = (SELECT group_concat(name, ',') FROM (
                 SELECT DISTINCT claude_folder.name AS name FROM transcript_file
                 JOIN claude_folder USING (claude_folder_id)
                 WHERE transcript_file.agent_id = ?1 ORDER BY name))
             WHERE agent_id = ?1",
        )?
        .execute(params![agent.agent_id])?;
    Ok(())
}

fn agents_to_settle(connection: &Connection) -> rusqlite::Result<Vec<KnownAgent>> {
    let mut agents: Vec<KnownAgent> = connection
        .prepare_cached(
            "WITH launch AS (
                 SELECT agent_launch.launched_session_id AS session_id, agent_launch.agent_id AS launched_by,
                        agent_launch.kind, agent_launch.description,
                        ROW_NUMBER() OVER (PARTITION BY agent_launch.launched_session_id ORDER BY agent_launch.launched_ms) AS launch_order
                 FROM agent_launch
                 JOIN session ON session.session_id = agent_launch.launched_session_id
                 LEFT JOIN tool_call ON tool_call.tool_call_id = agent_launch.tool_call_id
                 WHERE agent_launch.launched_session_id IN (
                         SELECT agent.session_id FROM agent_to_settle JOIN agent USING (agent_id))
                   AND agent_launch.continues_an_agent = 0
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
             FROM agent_to_settle
             JOIN agent USING (agent_id)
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
