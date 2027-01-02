use std::path::PathBuf;

pub use crate::sys::charkol_dev_logs_folder;
use crate::sys::{home_folder, HOME_VARIABLE};

const DEFAULT_DATABASE_PATH: &str = ".reeve/reeve.sqlite";
const SQUIRE_RUNS_PATH: &str = ".squire/runs";

pub fn squire_runs_folder() -> Result<PathBuf, String> {
    path_under_home(SQUIRE_RUNS_PATH)
}

pub fn default_database_path() -> Result<PathBuf, String> {
    path_under_home(DEFAULT_DATABASE_PATH)
}

pub fn path_under_home(path_under_home: &str) -> Result<PathBuf, String> {
    home_folder()
        .map(|home| home.join(path_under_home))
        .ok_or_else(|| format!("{HOME_VARIABLE} is not set, so name the path"))
}
