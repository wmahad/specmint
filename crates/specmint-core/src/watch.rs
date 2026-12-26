use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use notify_debouncer_full::notify::event::ModifyKind;
use notify_debouncer_full::notify::{EventKind, RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, Debouncer, RecommendedCache, new_debouncer};
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::generate::ConfigSource;
use crate::input::Input;

pub const DEBOUNCE: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnwatchedInput {
    NotLocal(String),
    ConfigNotLoaded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchTargets {
    pub files: Vec<PathBuf>,
    pub unwatched_input: Option<UnwatchedInput>,
    pub config_imports_unwatched: bool,
}

impl WatchTargets {
    pub fn announcement(&self) -> String {
        let mut lines = Vec::new();
        match &self.unwatched_input {
            Some(UnwatchedInput::NotLocal(input)) => lines.push(format!(
                "specmint: {input} is not a local file, so only the config is watched"
            )),
            Some(UnwatchedInput::ConfigNotLoaded) => lines.push(
                "specmint: the config can't be loaded, so the spec is not watched until it loads"
                    .to_owned(),
            ),
            None => {}
        }
        if self.config_imports_unwatched {
            let config = self
                .files
                .first()
                .map(|file| shown(std::slice::from_ref(file)));
            lines.push(format!(
                "specmint: files imported by {} are not watched, so restart after editing one",
                config.unwrap_or_default()
            ));
        }
        lines.push(format!("specmint: watching {}", shown(&self.files)));
        lines.join("\n")
    }
}

pub fn changed_line(paths: &[PathBuf]) -> String {
    format!("specmint: {} changed", shown(paths))
}

pub fn shown(paths: &[PathBuf]) -> String {
    let cwd = std::env::current_dir().ok();
    let real_cwd = cwd.as_deref().and_then(|cwd| cwd.canonicalize().ok());
    paths
        .iter()
        .map(|path| {
            [cwd.as_deref(), real_cwd.as_deref()]
                .into_iter()
                .flatten()
                .find_map(|base| path.strip_prefix(base).ok())
                .unwrap_or(path.as_path())
                .display()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    Changed(Vec<PathBuf>),
    Failed(String),
}

pub fn watch_targets(config: &ConfigSource, input: Option<String>) -> WatchTargets {
    let mut targets = WatchTargets {
        files: vec![absolute(config.path())],
        unwatched_input: None,
        config_imports_unwatched: config.path().extension().is_none_or(|ext| ext != "json"),
    };
    match config.load(input) {
        Ok(config) => match &config.input {
            Input::Path(path) => targets.files.push(absolute(path)),
            Input::Url(_) | Input::Git(_) => {
                targets.unwatched_input = Some(UnwatchedInput::NotLocal(config.input.to_string()));
            }
            Input::Inline(_) | Input::Object(_) => {}
        },
        Err(_) => targets.unwatched_input = Some(UnwatchedInput::ConfigNotLoaded),
    }
    targets
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

type Content = Option<[u8; 32]>;
type Files = Arc<Mutex<BTreeMap<PathBuf, Content>>>;

pub struct Watcher {
    debouncer: Debouncer<RecommendedWatcher, RecommendedCache>,
    files: Files,
    dirs: BTreeSet<PathBuf>,
}

impl Watcher {
    pub fn new(
        debounce: Duration,
        mut on_event: impl FnMut(WatchEvent) + Send + 'static,
    ) -> Result<Self> {
        let files = Files::default();
        let watched = Arc::clone(&files);
        let debouncer = new_debouncer(debounce, None, move |result: DebounceEventResult| {
            let events = match result {
                Ok(events) => events,
                Err(errors) => {
                    let text = errors
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("; ");
                    on_event(WatchEvent::Failed(format!("watching failed: {text}")));
                    return;
                }
            };
            let changed: BTreeSet<PathBuf> = {
                let mut watched = watched.lock().unwrap_or_else(PoisonError::into_inner);
                let touched: BTreeSet<PathBuf> = events
                    .iter()
                    .filter(|event| changes_content(&event.kind))
                    .flat_map(|event| event.paths.iter())
                    .filter(|path| watched.contains_key(*path))
                    .cloned()
                    .collect();
                touched
                    .into_iter()
                    .filter(|path| {
                        let now = content(path);
                        watched
                            .insert(path.clone(), now)
                            .is_none_or(|before| before != now)
                    })
                    .collect()
            };
            if !changed.is_empty() {
                on_event(WatchEvent::Changed(changed.into_iter().collect()));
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
        let mut watched = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        *watched = keys
            .into_iter()
            .map(|key| {
                let seen = watched.get(&key).copied().unwrap_or_else(|| content(&key));
                (key, seen)
            })
            .collect();
        result
    }
}

fn watch_key(file: &Path) -> Option<PathBuf> {
    let file = absolute(file);
    let dir = file.parent()?.canonicalize().ok()?;
    Some(dir.join(file.file_name()?))
}

fn content(file: &Path) -> Content {
    std::fs::read(file)
        .ok()
        .map(|bytes| Sha256::digest(bytes).into())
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
