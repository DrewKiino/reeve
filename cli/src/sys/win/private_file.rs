use std::io;
use std::path::Path;

pub fn keep_to_the_owner(_path_under_the_owners_profile: &Path) -> io::Result<()> {
    Ok(())
}
