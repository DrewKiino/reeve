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

pub fn link_launches_through_squire_runs(
    store: &Store,
    squire_runs_folder: &Path,
) -> Result<u64, String> {
    let Ok(run_folders) = fs::read_dir(squire_runs_folder) else {
        return Ok(0);
    };
    store.begin()?;
    match record_runs_and_link_launches(store, run_folders) {
        Ok(launches_linked) => {
            store.commit()?;
            Ok(launches_linked)
        }
        Err(store_failure) => {
            store.roll_back();
            Err(store_failure)
        }
    }
}

fn record_runs_and_link_launches(store: &Store, run_folders: fs::ReadDir) -> Result<u64, String> {
    for run_folder in run_folders.filter_map(Result::ok) {
        let Some(session_id) = run_folder.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(asked) = fs::read(run_folder.path().join(WHAT_SQUIRE_WAS_ASKED_FILE))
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
    let mut launches_linked = 0;
    for launch in store.first_launches_without_their_agent()? {
        if let Some(launched_session_id) = store.earliest_unclaimed_squire_run_after(&launch)? {
            store.record_launched_session(&launch.tool_call_id, &launched_session_id)?;
            launches_linked += 1;
        }
    }
    Ok(launches_linked)
}
