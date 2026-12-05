use std::fs;
use std::path::PathBuf;

const TRANSCRIPTS_FOLDER_UNDER_HOME: &str = ".claude/projects";
const STORE_FILE_UNDER_HOME: &str = ".reeve/reeve.sqlite";
const SQUIRE_RUNS_FOLDER_UNDER_HOME: &str = ".squire/runs";
const APP_DATA_FOLDERS_UNDER_HOME: &str = "Library/Application Support";
const CHARKOL_APP_DATA_FOLDER_PREFIX: &str = "com.coconutestates.Charkol";
const CHARKOL_TASK_RECORD_FILE: &str = "agent-tasks.jsonl";

pub struct CharkolTaskRecordFile {
    pub app_folder: String,
    pub path: PathBuf,
}

pub fn store_path_when_none_is_named() -> Result<PathBuf, String> {
    path_under_home(STORE_FILE_UNDER_HOME)
}

pub fn transcripts_folder_when_none_is_named() -> Result<PathBuf, String> {
    path_under_home(TRANSCRIPTS_FOLDER_UNDER_HOME)
}

pub fn squire_runs_folder() -> Result<PathBuf, String> {
    path_under_home(SQUIRE_RUNS_FOLDER_UNDER_HOME)
}

pub fn charkol_task_record_files() -> Result<Vec<CharkolTaskRecordFile>, String> {
    let Ok(app_data_folders) = fs::read_dir(path_under_home(APP_DATA_FOLDERS_UNDER_HOME)?) else {
        return Ok(Vec::new());
    };
    let mut task_record_files: Vec<CharkolTaskRecordFile> = app_data_folders
        .filter_map(Result::ok)
        .filter_map(|app_data_folder| {
            let app_folder = app_data_folder.file_name().to_str()?.to_owned();
            app_folder
                .starts_with(CHARKOL_APP_DATA_FOLDER_PREFIX)
                .then(|| CharkolTaskRecordFile {
                    path: app_data_folder.path().join(CHARKOL_TASK_RECORD_FILE),
                    app_folder,
                })
        })
        .filter(|task_record_file| task_record_file.path.is_file())
        .collect();
    task_record_files.sort_by(|first, second| first.app_folder.cmp(&second.app_folder));
    Ok(task_record_files)
}

fn path_under_home(path_under_home: &str) -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(path_under_home))
        .ok_or_else(|| "HOME is not set, so name the path".to_owned())
}
