use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};

const WRITE_LOCK_SUFFIX: &str = ".writing";

pub struct WriteLock {
    _held_until_dropped: File,
}

impl WriteLock {
    pub fn take(database_path: &Path) -> Result<Option<WriteLock>, String> {
        let turn_path = database_sibling_path(database_path, WRITE_LOCK_SUFFIX);
        if let Some(folder) = turn_path.parent() {
            fs::create_dir_all(folder)
                .map_err(|error| format!("{} cannot be created: {error}", folder.display()))?;
        }
        let file = File::create(&turn_path)
            .map_err(|error| format!("{} cannot be opened: {error}", turn_path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(WriteLock {
                _held_until_dropped: file,
            })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => {
                Err(format!("{} cannot be locked: {error}", turn_path.display()))
            }
        }
    }
}

pub fn database_sibling_path(database_path: &Path, suffix: &str) -> PathBuf {
    let mut path = database_path.as_os_str().to_owned();
    path.push(suffix);
    PathBuf::from(path)
}
