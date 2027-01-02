use std::fs;

use reeve::database::Database;
use reeve::parse_run::read_new_transcript_lines;

mod sessions;
use sessions::{append, turns, TURNS_BETWEEN_COMPACTIONS};

const TURNS_ADDED: usize = 50;

fn rows_written_for_the_same_new_lines(folder: &std::path::Path, contexts_before: usize) -> i64 {
    let project = folder.join(format!("projects/{contexts_before}"));
    fs::create_dir_all(&project).unwrap();
    let transcript = project.join(format!("session-of-{contexts_before}.jsonl"));
    let turns_before = contexts_before * TURNS_BETWEEN_COMPACTIONS;
    let database = Database::open(&folder.join(format!("{contexts_before}.sqlite")))
        .unwrap()
        .database;
    append(&transcript, &turns("main", 0..turns_before));
    read_new_transcript_lines(&database, std::slice::from_ref(&transcript)).unwrap();
    let rows_written = || {
        database
            .connection()
            .query_row("SELECT total_changes()", [], |row| row.get::<_, i64>(0))
            .unwrap()
    };
    let before = rows_written();
    append(
        &transcript,
        &turns("main", turns_before..turns_before + TURNS_ADDED),
    );
    read_new_transcript_lines(&database, &[transcript]).unwrap();
    rows_written() - before
}

#[test]
fn new_lines_cost_the_same_in_a_long_session_as_in_a_short_one() {
    let folder = std::env::temp_dir().join(format!("reeve-cost-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    for variable in ["HOME", "USERPROFILE", "LOCALAPPDATA"] {
        std::env::set_var(variable, &folder);
    }
    let in_a_short_session = rows_written_for_the_same_new_lines(&folder, 2);
    let in_a_long_session = rows_written_for_the_same_new_lines(&folder, 60);
    let _ = fs::remove_dir_all(&folder);
    assert!(
        in_a_long_session * 100 <= in_a_short_session * 105,
        "{in_a_long_session} rows in a long session, {in_a_short_session} in a short one"
    );
}
