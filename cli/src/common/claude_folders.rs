use std::path::{Path, PathBuf};

use rusqlite::{params, OptionalExtension};

use crate::common::database::Database;

const TRANSCRIPTS_FOLDER_IN_A_CLAUDE_FOLDER: &str = "projects";

pub struct ClaudeFolder {
    pub name: String,
    pub transcripts_folder: PathBuf,
}

pub fn claude_folders(database: &Database) -> Result<Vec<ClaudeFolder>, String> {
    database
        .connection()
        .prepare_cached("SELECT name, transcripts_folder FROM claude_folder WHERE is_watched = 1 ORDER BY claude_folder_id")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| {
                    Ok(ClaudeFolder {
                        name: row.get(0)?,
                        transcripts_folder: PathBuf::from(row.get::<_, String>(1)?),
                    })
                })?
                .collect()
        })
        .map_err(|error| format!("the database failed while listing its Claude folders: {error}"))
}

pub fn add_claude_folder(
    database: &Database,
    folder: &Path,
    name: Option<&str>,
) -> Result<ClaudeFolder, String> {
    let folder = std::fs::canonicalize(folder)
        .map_err(|error| format!("{} cannot be read: {error}", folder.display()))?;
    let transcripts_folder = if folder.join(TRANSCRIPTS_FOLDER_IN_A_CLAUDE_FOLDER).is_dir() {
        folder.join(TRANSCRIPTS_FOLDER_IN_A_CLAUDE_FOLDER)
    } else {
        folder
    };
    let name = name.map_or_else(|| name_of_a_folder(&transcripts_folder), str::to_owned);
    if name.is_empty() || name.contains(',') {
        return Err("a folder's name cannot be empty or hold a comma".to_owned());
    }
    database
        .connection()
        .execute(
            "INSERT INTO claude_folder (name, transcripts_folder) VALUES (?1, ?2)
             ON CONFLICT(transcripts_folder) DO UPDATE SET name = excluded.name, is_watched = 1",
            params![name, transcripts_folder.display().to_string()],
        )
        .map_err(|error| format!("the folder cannot be added under the name {name}: {error}"))?;
    Ok(ClaudeFolder {
        name,
        transcripts_folder,
    })
}

pub fn forget_claude_folder(database: &Database, name: &str) -> Result<(), String> {
    let folders_forgotten = database
        .connection()
        .execute(
            "UPDATE claude_folder SET is_watched = 0 WHERE name = ?1",
            params![name],
        )
        .map_err(|error| format!("the folder {name} cannot be removed: {error}"))?;
    if folders_forgotten == 0 {
        return Err(format!("reeve watches no folder named {name}"));
    }
    Ok(())
}

pub fn folder_holding(database: &Database, transcript_path: &str) -> Result<Option<i64>, String> {
    database
        .connection()
        .prepare_cached(
            "SELECT claude_folder_id FROM claude_folder
             WHERE substr(?1, 1, length(transcripts_folder)) = transcripts_folder
             ORDER BY length(transcripts_folder) DESC LIMIT 1",
        )
        .and_then(|mut statement| {
            statement
                .query_row(params![transcript_path], |row| row.get(0))
                .optional()
        })
        .map_err(|error| {
            format!("the database failed while finding a transcript's folder: {error}")
        })
}

fn name_of_a_folder(transcripts_folder: &Path) -> String {
    let named_after = if transcripts_folder.ends_with(TRANSCRIPTS_FOLDER_IN_A_CLAUDE_FOLDER) {
        transcripts_folder.parent().unwrap_or(transcripts_folder)
    } else {
        transcripts_folder
    };
    named_after
        .file_name()
        .map(|name| name.to_string_lossy().trim_start_matches('.').to_owned())
        .unwrap_or_default()
}
