const TEMPORARY_FOLDER_IN_GIT_BASH: &str = "/tmp";
const PROGRAM_EXTENSION: &str = ".exe";
const DRIVE_LENGTH: usize = 2;

pub fn in_one_spelling(path: &str) -> String {
    let path = path.replace('\\', "/");
    if let Some(below) = path
        .strip_prefix(TEMPORARY_FOLDER_IN_GIT_BASH)
        .filter(|below| below.is_empty() || below.starts_with('/'))
    {
        let temporary_folder = std::env::temp_dir()
            .display()
            .to_string()
            .replace('\\', "/");
        return with_a_capital_drive(format!("{}{below}", temporary_folder.trim_end_matches('/')));
    }
    let mut after_the_first_slash = path.strip_prefix('/').unwrap_or_default().chars();
    match (after_the_first_slash.next(), after_the_first_slash.next()) {
        (Some(drive), None | Some('/')) if drive.is_ascii_alphabetic() => format!(
            "{}:/{}",
            drive.to_ascii_uppercase(),
            after_the_first_slash.as_str()
        ),
        _ => with_a_capital_drive(path),
    }
}

pub fn parts_below_the_root(path: &str) -> Option<(&str, &str)> {
    if starts_at_a_drive(path) {
        return Some(path.split_at(DRIVE_LENGTH));
    }
    path.starts_with('/').then_some(("", path))
}

pub fn last_path_part(word: &str) -> &str {
    word.rsplit(['/', '\\']).next().unwrap_or(word)
}

pub fn program_named_by(word: &str) -> &str {
    let program = last_path_part(word);
    let before_the_extension = program.len().saturating_sub(PROGRAM_EXTENSION.len());
    match program.get(before_the_extension..) {
        Some(extension)
            if before_the_extension > 0 && extension.eq_ignore_ascii_case(PROGRAM_EXTENSION) =>
        {
            &program[..before_the_extension]
        }
        _ => program,
    }
}

fn starts_at_a_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() > DRIVE_LENGTH && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":/"
}

fn with_a_capital_drive(mut path: String) -> String {
    if starts_at_a_drive(&path) {
        path[..1].make_ascii_uppercase();
    }
    path
}
