use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use notify_debouncer_full::notify::event::ModifyKind;
use notify_debouncer_full::notify::{EventKind, RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, Debouncer, RecommendedCache, new_debouncer};

use crate::error::{Error, Result};
use crate::generate::ConfigSource;
use crate::input::Input;

pub const DEBOUNCE: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchTargets {
    pub files: Vec<PathBuf>,
    pub unwatched_input: Option<String>,
}

pub fn watch_targets(config: &ConfigSource, input: Option<String>) -> WatchTargets {
    let mut targets = WatchTargets {
        files: vec![absolute(config.path())],
        unwatched_input: None,
    };
    if let Ok(config) = config.load(input) {
        match &config.input {
            Input::Path(path) => targets.files.push(absolute(path)),
            Input::Url(_) | Input::Git(_) => {
                targets.unwatched_input = Some(config.input.to_string());
            }
            Input::Inline(_) | Input::Object(_) => {}
        }
    }
    targets
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

type Files = Arc<Mutex<BTreeSet<PathBuf>>>;

pub struct Watcher {
    debouncer: Debouncer<RecommendedWatcher, RecommendedCache>,
    files: Files,
    dirs: BTreeSet<PathBuf>,
}

impl Watcher {
    pub fn new(
        debounce: Duration,
        mut on_change: impl FnMut(Vec<PathBuf>) + Send + 'static,
    ) -> Result<Self> {
        let files = Files::default();
        let watched = Arc::clone(&files);
        let debouncer = new_debouncer(debounce, None, move |result: DebounceEventResult| {
            let Ok(events) = result else {
                return;
            };
            let changed: BTreeSet<PathBuf> = {
                let watched = watched.lock().unwrap_or_else(PoisonError::into_inner);
                events
                    .iter()
                    .filter(|event| changes_content(&event.kind))
                    .flat_map(|event| event.paths.iter())
                    .filter(|path| watched.contains(*path))
                    .cloned()
                    .collect()
            };
            if !changed.is_empty() {
                on_change(changed.into_iter().collect());
            }
        })
        .map_err(watch_error)?;
        Ok(Self {
            debouncer,
            files,
            dirs: BTreeSet::new(),
        })
    }

    pub fn watch(&mut self, files: &[PathBuf]) -> Result<()> {
        let keys: BTreeSet<PathBuf> = files.iter().filter_map(|file| watch_key(file)).collect();
        let dirs: BTreeSet<PathBuf> = keys
            .iter()
            .filter_map(|key| key.parent().map(Path::to_path_buf))
            .collect();
        for dir in self.dirs.difference(&dirs) {
            let _ = self.debouncer.unwatch(dir);
        }
        let mut result = Ok(());
        let mut watching = BTreeSet::new();
        for dir in dirs {
            if self.dirs.contains(&dir) {
                watching.insert(dir);
                continue;
            }
            match self.debouncer.watch(&dir, RecursiveMode::NonRecursive) {
                Ok(()) => {
                    watching.insert(dir);
                }
                Err(err) => result = Err(watch_error(err)),
            }
        }
        self.dirs = watching;
        *self.files.lock().unwrap_or_else(PoisonError::into_inner) = keys;
        result
    }
}

fn watch_key(file: &Path) -> Option<PathBuf> {
    let file = absolute(file);
    let dir = file.parent()?.canonicalize().ok()?;
    Some(dir.join(file.file_name()?))
}

fn changes_content(kind: &EventKind) -> bool {
    match kind {
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Any => true,
        EventKind::Modify(modify) => !matches!(modify, ModifyKind::Metadata(_)),
        EventKind::Access(_) | EventKind::Other => false,
    }
}

fn watch_error(err: impl std::fmt::Display) -> Error {
    Error::Watch(err.to_string())
}
