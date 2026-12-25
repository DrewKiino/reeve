pub fn in_one_spelling(path: &str) -> String {
    path.to_owned()
}

pub fn parts_below_the_root(path: &str) -> Option<(&str, &str)> {
    path.starts_with('/').then_some(("", path))
}

pub fn last_path_part(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

pub fn program_named_by(word: &str) -> &str {
    last_path_part(word)
}
