use std::path::PathBuf;

pub use crate::sys::charkol_dev_logs_folder;
use crate::sys::{home_folder, HOME_VARIABLE};

const USUAL_STORE_UNDER_HOME: &str = ".reeve/reeve.sqlite";
const SQUIRE_RUNS_FOLDER_UNDER_HOME: &str = ".squire/runs";

pub fn squire_runs_folder() -> Result<PathBuf, String> {
    path_under_home(SQUIRE_RUNS_FOLDER_UNDER_HOME)
}

pub fn usual_store_path() -> Result<PathBuf, String> {
    path_under_home(USUAL_STORE_UNDER_HOME)
}

pub fn path_under_home(path_under_home: &str) -> Result<PathBuf, String> {
    home_folder()
        .map(|home| home.join(path_under_home))
        .ok_or_else(|| format!("{HOME_VARIABLE} is not set, so name the path"))
}
