use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};

const WRITING_TURN_SUFFIX: &str = ".writing";

pub struct WritingTurn {
    _held_until_dropped: File,
}

impl WritingTurn {
    pub fn take(store_path: &Path) -> Result<Option<WritingTurn>, String> {
        let turn_path = beside_the_store(store_path, WRITING_TURN_SUFFIX);
        if let Some(folder) = turn_path.parent() {
            fs::create_dir_all(folder)
                .map_err(|error| format!("{} cannot be created: {error}", folder.display()))?;
        }
        let file = File::create(&turn_path)
            .map_err(|error| format!("{} cannot be opened: {error}", turn_path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(WritingTurn {
                _held_until_dropped: file,
            })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => {
                Err(format!("{} cannot be locked: {error}", turn_path.display()))
            }
        }
    }
}

pub fn beside_the_store(store_path: &Path, suffix: &str) -> PathBuf {
    let mut path = store_path.as_os_str().to_owned();
    path.push(suffix);
    PathBuf::from(path)
}
