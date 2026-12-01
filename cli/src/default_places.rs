use std::path::PathBuf;

const TRANSCRIPTS_FOLDER_UNDER_HOME: &str = ".claude/projects";
const STORE_FILE_UNDER_HOME: &str = ".reeve/reeve.sqlite";

pub fn store_path_when_none_is_named() -> Result<PathBuf, String> {
    path_under_home(STORE_FILE_UNDER_HOME)
}

pub fn transcripts_folder_when_none_is_named() -> Result<PathBuf, String> {
    path_under_home(TRANSCRIPTS_FOLDER_UNDER_HOME)
}

fn path_under_home(path_under_home: &str) -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(path_under_home))
        .ok_or_else(|| "HOME is not set, so name the path".to_owned())
}
