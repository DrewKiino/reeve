use std::io;
use std::path::Path;

pub fn restrict_to_owner(_path_under_the_owners_profile: &Path) -> io::Result<()> {
    Ok(())
}
