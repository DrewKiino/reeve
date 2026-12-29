use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::common::store::{SquireRunRow, Store};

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

pub fn record_every_squire_run(store: &Store, squire_runs_folder: &Path) -> Result<(), String> {
    let Ok(run_folders) = fs::read_dir(squire_runs_folder) else {
        return Ok(());
    };
    let known_runs = store.squire_runs_known()?;
    let new_runs = run_folders
        .filter_map(Result::ok)
        .filter_map(|run_folder| run_folder.file_name().to_str().map(str::to_owned))
        .filter(|session_id| !known_runs.contains(session_id))
        .collect();
    in_one_transaction(store, || record_runs(store, squire_runs_folder, new_runs))
}

pub fn link_new_launches(store: &Store, squire_runs_folder: &Path) -> Result<(), String> {
    in_one_transaction(store, || {
        let sessions = store.changed_sessions_without_a_squire_run()?;
        record_runs(store, squire_runs_folder, sessions)?;
        for launch in store.launches_to_link()? {
            if let Some(launched_session_id) = store.earliest_unclaimed_squire_run_after(&launch)? {
                store.record_launched_session(&launch.tool_call_id, &launched_session_id)?;
            }
        }
        store.forget_the_launches_to_link()
    })
}

fn in_one_transaction(
    store: &Store,
    change: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    store.begin()?;
    match change() {
        Ok(()) => store.commit(),
        Err(failure) => {
            store.roll_back();
            Err(failure)
        }
    }
}

fn record_runs(
    store: &Store,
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
        store.insert_squire_run(&SquireRunRow {
            session_id: &session_id,
            kind: asked.subagent_type.as_deref(),
            description: asked.description.as_deref(),
        })?;
    }
    Ok(())
}
