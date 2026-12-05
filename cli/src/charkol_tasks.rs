use std::fs;

use serde::Deserialize;

use crate::default_places::CharkolTaskRecordFile;
use crate::store::{CharkolTaskRevertRow, CharkolTaskTurnRow, Store};

const LINE_END: u8 = b'\n';

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum CharkolTaskRecord {
    Turn {
        task_id: i64,
        agent_id: String,
        provider: String,
        claude_session_id: Option<String>,
        split: Option<TaskSplit>,
        sent_ms: i64,
        ended_ms: i64,
        outcome: String,
        compactions: i64,
    },
    Revert {
        task_id: i64,
        at_ms: i64,
    },
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum TaskSplit {
    On,
    Off,
}

impl TaskSplit {
    fn stored_name(self) -> &'static str {
        match self {
            TaskSplit::On => "on",
            TaskSplit::Off => "off",
        }
    }
}

pub fn read_charkol_task_records(
    store: &Store,
    task_record_files: &[CharkolTaskRecordFile],
) -> Result<u64, String> {
    store.begin()?;
    match record_every_complete_line(store, task_record_files) {
        Ok(lines_that_could_not_be_read) => {
            store.commit()?;
            Ok(lines_that_could_not_be_read)
        }
        Err(store_failure) => {
            store.roll_back();
            Err(store_failure)
        }
    }
}

fn record_every_complete_line(
    store: &Store,
    task_record_files: &[CharkolTaskRecordFile],
) -> Result<u64, String> {
    let mut lines_that_could_not_be_read = 0;
    for task_record_file in task_record_files {
        let Ok(task_records) = fs::read(&task_record_file.path) else {
            continue;
        };
        let complete_lines = match task_records.iter().rposition(|byte| *byte == LINE_END) {
            Some(last_line_end) => &task_records[..last_line_end],
            None => continue,
        };
        for line in complete_lines.split(|byte| *byte == LINE_END) {
            if line.is_empty() {
                continue;
            }
            match serde_json::from_slice::<CharkolTaskRecord>(line) {
                Ok(task_record) => record(store, &task_record_file.app_folder, task_record)?,
                Err(_) => lines_that_could_not_be_read += 1,
            }
        }
    }
    Ok(lines_that_could_not_be_read)
}

fn record(store: &Store, app_folder: &str, task_record: CharkolTaskRecord) -> Result<(), String> {
    match task_record {
        CharkolTaskRecord::Turn {
            task_id,
            agent_id,
            provider,
            claude_session_id,
            split,
            sent_ms,
            ended_ms,
            outcome,
            compactions,
        } => store.insert_charkol_task_turn(&CharkolTaskTurnRow {
            app_folder,
            task_id,
            agent_id: &agent_id,
            provider: &provider,
            session_id: claude_session_id.as_deref(),
            split: split.map(TaskSplit::stored_name),
            sent_ms,
            ended_ms,
            outcome: &outcome,
            compactions,
        }),
        CharkolTaskRecord::Revert { task_id, at_ms } => {
            store.insert_charkol_task_revert(&CharkolTaskRevertRow {
                app_folder,
                task_id,
                at_ms,
            })
        }
    }
}
