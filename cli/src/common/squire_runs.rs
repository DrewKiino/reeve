use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::common::database::{Database, SquireRunRow};

const WHAT_SQUIRE_WAS_ASKED_FILE: &str = "asked.json";

#[derive(Deserialize)]
struct WhatSquireWasAsked {
    asked: Option<AskedLaunch>,
}

#[derive(Deserialize)]
struct AskedLaunch {
    subagent_type: Option<String>,
    description: Option<String>,
}

pub fn record_every_squire_run(
    database: &Database,
    squire_runs_folder: &Path,
) -> Result<(), String> {
    let Ok(run_folders) = fs::read_dir(squire_runs_folder) else {
        return Ok(());
    };
    let known_runs = database.squire_runs_known()?;
    let new_runs = run_folders
        .filter_map(Result::ok)
        .filter_map(|run_folder| run_folder.file_name().to_str().map(str::to_owned))
        .filter(|session_id| !known_runs.contains(session_id))
        .collect();
    in_one_transaction(database, || {
        record_runs(database, squire_runs_folder, new_runs)
    })
}

pub fn link_new_launches(database: &Database, squire_runs_folder: &Path) -> Result<(), String> {
    in_one_transaction(database, || {
        let sessions = database.changed_sessions_without_a_squire_run()?;
        record_runs(database, squire_runs_folder, sessions)?;
        for launch in database.pending_launch_links()? {
            if let Some(launched_session_id) =
                database.earliest_unclaimed_squire_run_after(&launch)?
            {
                database.record_launched_session(&launch.tool_call_id, &launched_session_id)?;
            }
        }
        database.clear_pending_launch_links()
    })
}

fn in_one_transaction(
    database: &Database,
    change: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    database.begin()?;
    match change() {
        Ok(()) => database.commit(),
        Err(failure) => {
            database.roll_back();
            Err(failure)
        }
    }
}

fn record_runs(
    database: &Database,
    squire_runs_folder: &Path,
    session_ids: Vec<String>,
) -> Result<(), String> {
    for session_id in session_ids {
        let what_was_asked = squire_runs_folder
            .join(&session_id)
            .join(WHAT_SQUIRE_WAS_ASKED_FILE);
        let Some(asked) = fs::read(what_was_asked)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<WhatSquireWasAsked>(&bytes).ok())
            .and_then(|what_was_asked| what_was_asked.asked)
        else {
            continue;
        };
        database.insert_squire_run(&SquireRunRow {
            session_id: &session_id,
            kind: asked.subagent_type.as_deref(),
            description: asked.description.as_deref(),
        })?;
    }
    Ok(())
}
