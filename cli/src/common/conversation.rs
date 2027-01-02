use std::collections::HashSet;

use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::common::shell_command::TicketCommand;

const START_OF_AN_INTERRUPTION: &str = "[Request interrupted";
const START_OF_A_HARNESS_BLOCK: &str = "<";
const START_OF_A_CONTINUED_SESSION: &str =
    "This session is being continued from a previous conversation";
pub const ENTRY_POINT_OF_THE_TERMINAL: &str = "cli";
pub const ORIGIN_OF_A_PERSON: &str = "human";
const ENTRY_POINT_OF_A_PROGRAM: &str = "sdk-cli";
const SOURCE_OF_A_PROGRAM_PROMPT: &str = "sdk";
const GIT: &str = "git";
const GIT_ACTIONS_NOTED_WITHOUT_A_RESULT: [&str; 6] =
    ["commit", "push", "merge", "rebase", "cherry-pick", "tag"];

#[derive(Clone, Copy)]
pub struct WhereItHappened<'record> {
    pub record_id: i64,
    pub session_id: &'record str,
    pub agent_id: &'record str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Author {
    Person,
    Launcher,
    AnotherSession,
    Harness,
    Session,
    Agent,
}

impl Author {
    pub fn stored_name(self) -> &'static str {
        match self {
            Author::Person => "person",
            Author::Launcher => "launcher",
            Author::AnotherSession => "another session",
            Author::Harness => "harness",
            Author::Session => "session",
            Author::Agent => "agent",
        }
    }
}

pub struct PromptMarks<'record> {
    pub origin: Option<&'record str>,
    pub prompt_source: Option<&'record str>,
    pub entry_point: Option<&'record str>,
    pub is_meta: bool,
    pub is_compact_summary: bool,
    pub was_launched_by_an_agent: bool,
}

pub fn who_wrote_a_prompt(marks: &PromptMarks, text: &str) -> (Author, &'static str) {
    if marks.is_compact_summary || text.contains(START_OF_A_CONTINUED_SESSION) {
        return (Author::Harness, "summary");
    }
    if marks.is_meta {
        return (Author::Harness, "note");
    }
    if text.starts_with(START_OF_AN_INTERRUPTION) {
        return (Author::Harness, "interruption");
    }
    let was_typed_in_a_terminal = marks.origin == Some(ORIGIN_OF_A_PERSON)
        && marks.entry_point == Some(ENTRY_POINT_OF_THE_TERMINAL);
    let came_from_a_program =
        marks.was_launched_by_an_agent || marks.entry_point == Some(ENTRY_POINT_OF_A_PROGRAM);
    let person_or_launcher = if came_from_a_program && !was_typed_in_a_terminal {
        Author::Launcher
    } else {
        Author::Person
    };
    match marks.origin {
        Some(ORIGIN_OF_A_PERSON) => (person_or_launcher, "prompt"),
        Some("peer" | "coordinator") => (Author::AnotherSession, "prompt"),
        Some(_) => (Author::Harness, "notification"),
        None if marks.prompt_source == Some(SOURCE_OF_A_PROGRAM_PROMPT) => {
            (Author::Launcher, "prompt")
        }
        None if marks.prompt_source.is_some() => (Author::Harness, "notification"),
        None if text.trim_start().starts_with(START_OF_A_HARNESS_BLOCK) => {
            (Author::Harness, "note")
        }
        None => (person_or_launcher, "prompt"),
    }
}

pub struct MessageWritten<'record> {
    pub place: WhereItHappened<'record>,
    pub position: usize,
    pub at_ms: i64,
    pub author: Author,
    pub kind: &'static str,
    pub was_sent_while_busy: bool,
    pub api_message_id: Option<&'record str>,
    pub text: &'record str,
}

pub fn record_message(connection: &Connection, message: &MessageWritten) -> Result<(), String> {
    if message.text.trim().is_empty() {
        return Ok(());
    }
    let message_row_id = connection
        .prepare_cached(
            "INSERT INTO message (record_id, position, session_id, agent_id, at_ms, author, kind,
             was_sent_while_busy, api_message_id, text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )
        .and_then(|mut statement| {
            statement.insert(params![
                message.place.record_id,
                message.position as i64,
                message.place.session_id,
                message.place.agent_id,
                message.at_ms,
                message.author.stored_name(),
                message.kind,
                message.was_sent_while_busy,
                message.api_message_id,
                message.text
            ])
        })
        .map_err(describe_failure)?;
    if message.kind == "summary" {
        return Ok(());
    }
    connection
        .prepare_cached("INSERT INTO message_search (rowid, text) VALUES (?1, ?2)")
        .and_then(|mut statement| statement.execute(params![message_row_id, message.text]))
        .map(|_| ())
        .map_err(describe_failure)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolUseResult<'record> {
    file_path: Option<String>,
    #[serde(rename = "type")]
    change_kind: Option<String>,
    content: Option<serde_json::Value>,
    #[serde(borrow)]
    structured_patch: Option<&'record RawValue>,
    #[serde(borrow)]
    bash_edit_diff: Option<BashEditDiff<'record>>,
    git_operation: Option<GitOperation>,
}

#[derive(Deserialize)]
struct BashEditDiff<'record> {
    #[serde(borrow)]
    files: Option<Vec<ChangedFile<'record>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChangedFile<'record> {
    file_path: Option<String>,
    #[serde(borrow)]
    hunks: Option<&'record RawValue>,
}

#[derive(Deserialize)]
struct Hunk {
    lines: Vec<String>,
}

#[derive(Deserialize)]
struct GitOperation {
    commit: Option<GitStep>,
    push: Option<GitStep>,
    branch: Option<GitStep>,
    pr: Option<GitStep>,
}

#[derive(Deserialize, Default)]
struct GitStep {
    sha: Option<String>,
    kind: Option<String>,
    branch: Option<String>,
    #[serde(rename = "ref")]
    reference: Option<String>,
    action: Option<String>,
    number: Option<i64>,
    url: Option<String>,
}

pub struct ToolOutcome<'record> {
    pub place: WhereItHappened<'record>,
    pub tool_call_id: &'record str,
    pub returned_ms: i64,
    pub was_an_error: bool,
    pub tool_use_result: Option<&'record RawValue>,
}

pub fn record_what_a_tool_changed(
    connection: &Connection,
    outcome: &ToolOutcome,
) -> Result<(), String> {
    let result = outcome
        .tool_use_result
        .and_then(|result| serde_json::from_str::<ToolUseResult>(result.get()).ok());
    let mut git_actions_noted = HashSet::new();
    if let Some(result) = result {
        record_file_changes(connection, outcome, &result)?;
        if let Some(git) = result.git_operation {
            for (step, action_when_unnamed) in [
                (git.commit, "commit"),
                (git.push, "push"),
                (git.branch, "branch"),
                (git.pr, "pr"),
            ] {
                let Some(step) = step else {
                    continue;
                };
                let action = match (
                    action_when_unnamed,
                    step.kind.as_deref(),
                    step.action.as_deref(),
                ) {
                    ("commit", Some("committed") | None, _) => "commit".to_owned(),
                    ("commit", Some("cherry-picked"), _) => "cherry-pick".to_owned(),
                    ("commit", Some(kind), _) => kind.to_owned(),
                    ("branch", _, Some("merged")) => "merge".to_owned(),
                    ("branch", _, Some("rebased")) => "rebase".to_owned(),
                    ("pr", _, Some(action)) => format!("pr {action}"),
                    (_, _, Some(action)) => action.to_owned(),
                    (unnamed, _, None) => unnamed.to_owned(),
                };
                record_git_action(connection, outcome, git_actions_noted.len(), &action, &step)?;
                git_actions_noted.insert(action);
            }
        }
    }
    if outcome.was_an_error {
        return Ok(());
    }
    let git_programs: Vec<String> = connection
        .prepare_cached(
            "SELECT DISTINCT subcommand FROM bash_program
             WHERE tool_call_id = ?1 AND program = ?2 AND subcommand IS NOT NULL",
        )
        .and_then(|mut statement| {
            statement
                .query_map(params![outcome.tool_call_id, GIT], |row| row.get(0))?
                .collect()
        })
        .map_err(describe_failure)?;
    for action in git_programs {
        if GIT_ACTIONS_NOTED_WITHOUT_A_RESULT.contains(&action.as_str())
            && !git_actions_noted.contains(&action)
        {
            record_git_action(
                connection,
                outcome,
                git_actions_noted.len(),
                &action,
                &GitStep::default(),
            )?;
            git_actions_noted.insert(action);
        }
    }
    Ok(())
}

fn record_git_action(
    connection: &Connection,
    outcome: &ToolOutcome,
    position: usize,
    action: &str,
    step: &GitStep,
) -> Result<(), String> {
    connection
        .prepare_cached(
            "INSERT INTO git_action (tool_call_id, position, session_id, agent_id, at_ms, action, branch,
             reference, commit_sha, pull_request, url)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) ON CONFLICT(tool_call_id, position) DO NOTHING",
        )
        .and_then(|mut statement| {
            statement.execute(params![
                outcome.tool_call_id,
                position as i64,
                outcome.place.session_id,
                outcome.place.agent_id,
                outcome.returned_ms,
                action,
                step.branch,
                step.reference,
                step.sha,
                step.number,
                step.url
            ])
        })
        .map(|_| ())
        .map_err(describe_failure)
}

fn record_file_changes(
    connection: &Connection,
    outcome: &ToolOutcome,
    result: &ToolUseResult,
) -> Result<(), String> {
    let edited_by_a_file_tool = result.structured_patch.map(|hunks| {
        let text_of_a_new_file = (result.change_kind.as_deref() == Some("create"))
            .then(|| result.content.as_ref().and_then(|content| content.as_str()))
            .flatten();
        (result.file_path.as_deref(), Some(hunks), text_of_a_new_file)
    });
    let edited_by_a_command = result
        .bash_edit_diff
        .iter()
        .filter_map(|diff| diff.files.as_ref())
        .flatten()
        .map(|file| (file.file_path.as_deref(), file.hunks, None));
    for (position, (path, hunks, text_of_a_new_file)) in edited_by_a_file_tool
        .into_iter()
        .chain(edited_by_a_command)
        .enumerate()
    {
        let Some(path) = path else {
            continue;
        };
        let parsed_hunks: Vec<Hunk> = hunks
            .and_then(|hunks| serde_json::from_str(hunks.get()).ok())
            .unwrap_or_default();
        let lines_starting_with = |start: char| {
            parsed_hunks
                .iter()
                .flat_map(|hunk| &hunk.lines)
                .filter(|line| line.starts_with(start))
                .count()
        };
        let lines_added = lines_starting_with('+')
            + text_of_a_new_file.map_or(0, |text: &str| text.lines().count());
        connection
            .prepare_cached(
                "INSERT INTO file_change (tool_call_id, position, session_id, agent_id, at_ms, path,
                 lines_added, lines_removed, hunks)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT(tool_call_id, position) DO NOTHING",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    outcome.tool_call_id,
                    position as i64,
                    outcome.place.session_id,
                    outcome.place.agent_id,
                    outcome.returned_ms,
                    path,
                    lines_added as i64,
                    lines_starting_with('-') as i64,
                    hunks.map(RawValue::get)
                ])
            })
            .map_err(describe_failure)?;
    }
    Ok(())
}

pub fn record_ticket_action(
    connection: &Connection,
    place: WhereItHappened,
    tool_call_id: &str,
    position: usize,
    at_ms: i64,
    ticket_command: &TicketCommand,
) -> Result<(), String> {
    connection
        .prepare_cached(
            "INSERT INTO ticket_action (tool_call_id, position, session_id, agent_id, at_ms, action, repository, ticket_number)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT(tool_call_id, position) DO NOTHING",
        )
        .and_then(|mut statement| {
            statement.execute(params![
                tool_call_id,
                position as i64,
                place.session_id,
                place.agent_id,
                at_ms,
                ticket_command.action,
                ticket_command.repository,
                ticket_command.ticket_number
            ])
        })
        .map(|_| ())
        .map_err(describe_failure)
}

fn describe_failure(error: rusqlite::Error) -> String {
    format!("the database failed while recording what a session said and did: {error}")
}
