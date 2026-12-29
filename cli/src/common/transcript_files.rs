use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::common::transcript_records::SubagentMeta;

const TRANSCRIPT_EXTENSION: &str = "jsonl";
const SUBAGENTS_FOLDER_NAME: &str = "subagents";
const SUBAGENT_FILE_PREFIX: &str = "agent-";
const SUBAGENT_META_EXTENSION: &str = "meta.json";

pub struct TranscriptFile {
    pub path: PathBuf,
    pub project_folder: String,
    pub session_id: String,
    pub agent_id: String,
    pub is_main_thread: bool,
}

impl TranscriptFile {
    pub fn subagent_meta(&self) -> SubagentMeta {
        if self.is_main_thread {
            return SubagentMeta::default();
        }
        fs::read(self.path.with_extension(SUBAGENT_META_EXTENSION))
            .ok()
            .and_then(|meta_bytes| serde_json::from_slice(&meta_bytes).ok())
            .unwrap_or_default()
    }
}

pub fn transcript_files_under(requested_paths: &[PathBuf]) -> Result<Vec<TranscriptFile>, String> {
    let mut transcript_paths = BTreeSet::new();
    for requested_path in requested_paths {
        let absolute_path = fs::canonicalize(requested_path)
            .map_err(|error| format!("{} cannot be read: {error}", requested_path.display()))?;
        if absolute_path.is_dir() {
            collect_transcripts_in_folder(&absolute_path, &mut transcript_paths)?;
            continue;
        }
        let subagents_folder = absolute_path.with_extension("").join(SUBAGENTS_FOLDER_NAME);
        if subagents_folder.is_dir() {
            collect_transcripts_in_folder(&subagents_folder, &mut transcript_paths)?;
        }
        transcript_paths.insert(absolute_path);
    }
    Ok(transcript_paths
        .into_iter()
        .filter_map(describe_transcript_path)
        .collect())
}

fn collect_transcripts_in_folder(
    folder: &Path,
    transcript_paths: &mut BTreeSet<PathBuf>,
) -> Result<(), String> {
    let entries = fs::read_dir(folder)
        .map_err(|error| format!("{} cannot be listed: {error}", folder.display()))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| format!("{} cannot be listed: {error}", folder.display()))?;
        let entry_path = entry.path();
        let Ok(entry_type) = entry.file_type() else {
            continue;
        };
        if entry_type.is_dir() {
            collect_transcripts_in_folder(&entry_path, transcript_paths)?;
        } else if entry_type.is_file()
            && entry_path
                .extension()
                .is_some_and(|extension| extension == TRANSCRIPT_EXTENSION)
        {
            transcript_paths.insert(entry_path);
        }
    }
    Ok(())
}

pub fn transcript_files_at(changed_path: &Path) -> Vec<TranscriptFile> {
    let mut transcript_paths = BTreeSet::new();
    let Ok(metadata) = fs::symlink_metadata(changed_path) else {
        return Vec::new();
    };
    if metadata.is_dir() {
        let _ = collect_transcripts_in_folder(changed_path, &mut transcript_paths);
    } else if metadata.is_file()
        && changed_path
            .extension()
            .is_some_and(|extension| extension == TRANSCRIPT_EXTENSION)
    {
        transcript_paths.insert(changed_path.to_owned());
    }
    transcript_paths
        .into_iter()
        .filter_map(describe_transcript_path)
        .collect()
}

fn describe_transcript_path(path: PathBuf) -> Option<TranscriptFile> {
    let file_stem = path.file_stem()?.to_str()?.to_owned();
    let subagents_folder = path.ancestors().skip(1).find(|ancestor| {
        ancestor
            .file_name()
            .is_some_and(|name| name == SUBAGENTS_FOLDER_NAME)
    });
    match subagents_folder {
        Some(subagents_folder) => {
            let session_folder = subagents_folder.parent()?;
            Some(TranscriptFile {
                project_folder: folder_name(session_folder.parent()?)?,
                session_id: folder_name(session_folder)?,
                agent_id: file_stem
                    .strip_prefix(SUBAGENT_FILE_PREFIX)
                    .unwrap_or(&file_stem)
                    .to_owned(),
                is_main_thread: false,
                path,
            })
        }
        None => Some(TranscriptFile {
            project_folder: folder_name(path.parent()?)?,
            session_id: file_stem.clone(),
            agent_id: file_stem,
            is_main_thread: true,
            path,
        }),
    }
}

fn folder_name(folder: &Path) -> Option<String> {
    Some(folder.file_name()?.to_str()?.to_owned())
}
