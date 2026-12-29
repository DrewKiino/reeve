use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use notify::event::ModifyKind;
use notify::{recommended_watcher, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

type Report = notify::Result<Event>;

#[derive(Default)]
pub struct Changes {
    pub paths: BTreeSet<PathBuf>,
    pub some_may_be_missing: bool,
}

#[derive(Default)]
pub struct TranscriptWatch {
    watching: Option<Watching>,
    said_that_it_cannot_watch: bool,
}

struct Watching {
    folders: Vec<PathBuf>,
    reports: Receiver<Report>,
    _watcher: RecommendedWatcher,
}

impl TranscriptWatch {
    pub fn changes_in(&mut self, folders: &[PathBuf]) -> Changes {
        if self
            .watching
            .as_ref()
            .is_none_or(|watching| watching.folders != folders)
        {
            self.watching = match start_watching(folders) {
                Ok(watching) => Some(watching),
                Err(failure) => {
                    if !std::mem::replace(&mut self.said_that_it_cannot_watch, true) {
                        eprintln!("reeve: its folders cannot be watched, so it looks through them every time: {failure}");
                    }
                    None
                }
            };
            return Changes {
                paths: BTreeSet::new(),
                some_may_be_missing: true,
            };
        }
        let mut changes = Changes::default();
        if let Some(watching) = &self.watching {
            for report in watching.reports.try_iter() {
                changes.add(report);
            }
        }
        changes
    }
}

impl Changes {
    fn add(&mut self, report: Report) {
        let Ok(event) = report else {
            self.some_may_be_missing = true;
            return;
        };
        if event.need_rescan() {
            self.some_may_be_missing = true;
        }
        let may_bring_a_whole_folder = matches!(
            event.kind,
            EventKind::Any | EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(_))
        );
        self.paths.extend(
            event
                .paths
                .into_iter()
                .filter(|path| is_a_transcript(path) || may_bring_a_whole_folder && path.is_dir()),
        );
    }
}

fn is_a_transcript(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "jsonl")
}

fn start_watching(folders: &[PathBuf]) -> notify::Result<Watching> {
    let (sender, reports) = channel();
    let mut watcher = recommended_watcher(sender)?;
    for folder in folders {
        watcher.watch(folder, RecursiveMode::Recursive)?;
    }
    Ok(Watching {
        folders: folders.to_vec(),
        reports,
        _watcher: watcher,
    })
}
