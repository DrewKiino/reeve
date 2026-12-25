use std::path::PathBuf;

pub const HOME_VARIABLE: &str = "HOME";
const CHARKOL_DEV_LOGS_FOLDER_UNDER_HOME: &str =
    "Library/Application Support/com.coconutestates.Charkol.dev/logs";

pub fn home_folder() -> Option<PathBuf> {
    std::env::var_os(HOME_VARIABLE).map(PathBuf::from)
}

pub fn charkol_dev_logs_folder() -> Result<PathBuf, String> {
    home_folder()
        .map(|home| home.join(CHARKOL_DEV_LOGS_FOLDER_UNDER_HOME))
        .ok_or_else(|| format!("{HOME_VARIABLE} is not set, so name the path"))
}
