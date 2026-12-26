use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use notify_debouncer_full::notify::event::ModifyKind;
use notify_debouncer_full::notify::{EventKind, RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, Debouncer, RecommendedCache, new_debouncer};
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::generate::{ConfigSource, name_prefix};
use crate::input::Input;

pub const DEBOUNCE: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnwatchedInput {
    NotLocal(String),
    ConfigNotLoaded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unwatched {
    pub name: Option<String>,
    pub reason: UnwatchedInput,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchTargets {
    pub files: Vec<PathBuf>,
    pub unwatched: Vec<Unwatched>,
    pub config_imports_unwatched: bool,
    pub specs_by_config: Vec<Vec<PathBuf>>,
}

impl WatchTargets {
    pub fn announcement(&self) -> String {
        let mut lines = Vec::new();
        let several = self.specs_by_config.len() > 1;
        for unwatched in &self.unwatched {
            let prefix = name_prefix(unwatched.name.as_deref());
            lines.push(match &unwatched.reason {
                UnwatchedInput::NotLocal(input) => format!(
                    "specmint: {prefix}{input} is not a local file, so {}",
                    if several {
                        "its spec is not watched"
                    } else {
                        "only the config is watched"
                    }
                ),
                UnwatchedInput::ConfigNotLoaded => format!(
                    "specmint: {prefix}the config can't be loaded, so {} spec is not watched until it loads",
                    if several { "its" } else { "the" }
                ),
            });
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

    pub fn affected(&self, changed: &[PathBuf]) -> Option<Vec<usize>> {
        affected_configs(self.files.first()?, &self.specs_by_config, changed)
    }
}

pub fn affected_configs(
    config: &Path,
    specs_by_config: &[Vec<PathBuf>],
    changed: &[PathBuf],
) -> Option<Vec<usize>> {
    let changed: BTreeSet<PathBuf> = changed.iter().filter_map(|path| watch_key(path)).collect();
    if watch_key(config).is_none_or(|config| changed.contains(&config)) {
        return None;
    }
    Some(
        specs_by_config
            .iter()
            .enumerate()
            .filter(|(_, specs)| {
                specs
                    .iter()
                    .filter_map(|spec| watch_key(spec))
                    .any(|spec| changed.contains(&spec))
            })
            .map(|(index, _)| index)
            .collect(),
    )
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
        unwatched: Vec::new(),
        config_imports_unwatched: config.path().extension().is_none_or(|ext| ext != "json"),
        specs_by_config: Vec::new(),
    };
    let entries = match config.entries(input.as_deref()) {
        Ok(entries) => entries,
        Err(_) => {
            targets.unwatched.push(Unwatched {
                name: None,
                reason: UnwatchedInput::ConfigNotLoaded,
            });
            return targets;
        }
    };
    for entry in entries {
        let name = entry.name.clone();
        let mut files = Vec::new();
        match entry.source.load(input.clone()) {
            Ok(config) => match &config.input {
                Input::Path(path) => files.push(absolute(path)),
                Input::Url(_) | Input::Git(_) => targets.unwatched.push(Unwatched {
                    name,
                    reason: UnwatchedInput::NotLocal(config.input.to_string()),
                }),
                Input::Inline(_) | Input::Object(_) => {}
            },
            Err(_) => targets.unwatched.push(Unwatched {
                name,
                reason: UnwatchedInput::ConfigNotLoaded,
            }),
        }
        for file in &files {
            if !targets.files.contains(file) {
                targets.files.push(file.clone());
            }
        }
        targets.specs_by_config.push(files);
    }
    targets
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

type Fingerprint = Option<[u8; 32]>;

#[derive(Clone, Copy)]
struct Seen {
    fingerprint: Fingerprint,
    modified: Option<SystemTime>,
}

#[derive(Default)]
struct Watched {
    files: BTreeMap<PathBuf, Seen>,
    run_failed: bool,
}

pub struct Watcher {
    debouncer: Debouncer<RecommendedWatcher, RecommendedCache>,
    watched: Arc<Mutex<Watched>>,
    dirs: BTreeSet<PathBuf>,
}

impl Watcher {
    pub fn new(
        debounce: Duration,
        mut on_event: impl FnMut(WatchEvent) + Send + 'static,
    ) -> Result<Self> {
        let watched = Arc::<Mutex<Watched>>::default();
        let shared = Arc::clone(&watched);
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
                let mut watched = lock(&shared);
                let touched: BTreeSet<PathBuf> = events
                    .iter()
                    .filter(|event| changes_content(&event.kind))
                    .flat_map(|event| event.paths.iter())
                    .filter(|path| watched.files.contains_key(*path))
                    .cloned()
                    .collect();
                touched
                    .into_iter()
                    .filter(|path| {
                        let now = seen(path);
                        let run_failed = watched.run_failed;
                        watched
                            .files
                            .insert(path.clone(), now)
                            .is_none_or(|before| {
                                before.fingerprint != now.fingerprint
                                    || (run_failed && before.modified != now.modified)
                            })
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
            watched,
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
        let mut watched = lock(&self.watched);
        watched.run_failed = false;
        watched.files = keys
            .into_iter()
            .map(|key| {
                let before = watched.files.get(&key).copied();
                let before = before.unwrap_or_else(|| seen(&key));
                (key, before)
            })
            .collect();
        result
    }

    pub fn run_failed(&self) {
        lock(&self.watched).run_failed = true;
    }
}

fn lock(watched: &Mutex<Watched>) -> MutexGuard<'_, Watched> {
    watched.lock().unwrap_or_else(PoisonError::into_inner)
}

fn watch_key(file: &Path) -> Option<PathBuf> {
    let file = absolute(file);
    let dir = file.parent()?.canonicalize().ok()?;
    Some(dir.join(file.file_name()?))
}

fn seen(file: &Path) -> Seen {
    Seen {
        modified: std::fs::metadata(file)
            .and_then(|metadata| metadata.modified())
            .ok(),
        fingerprint: fingerprint(file),
    }
}

fn fingerprint(file: &Path) -> Fingerprint {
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
