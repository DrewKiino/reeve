use std::fs::{self, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

const ONLY_THE_OWNER_READS_AND_WRITES: u32 = 0o600;

pub fn restrict_to_owner(path: &Path) -> io::Result<()> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(ONLY_THE_OWNER_READS_AND_WRITES)
        .open(path)?;
    fs::set_permissions(
        path,
        Permissions::from_mode(ONLY_THE_OWNER_READS_AND_WRITES),
    )
}
