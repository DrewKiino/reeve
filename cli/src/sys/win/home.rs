use std::path::PathBuf;

pub const HOME_VARIABLE: &str = "USERPROFILE";
const LOCAL_APP_DATA_VARIABLE: &str = "LOCALAPPDATA";
const CHARKOL_DEV_LOGS_FOLDER_UNDER_LOCAL_APP_DATA: &str = "com.coconutestates.Charkol.dev/logs";

pub fn home_folder() -> Option<PathBuf> {
    std::env::var_os(HOME_VARIABLE).map(PathBuf::from)
}

pub fn charkol_dev_logs_folder() -> Result<PathBuf, String> {
    std::env::var_os(LOCAL_APP_DATA_VARIABLE)
        .map(|folder| PathBuf::from(folder).join(CHARKOL_DEV_LOGS_FOLDER_UNDER_LOCAL_APP_DATA))
        .ok_or_else(|| format!("{LOCAL_APP_DATA_VARIABLE} is not set, so name the path"))
}
