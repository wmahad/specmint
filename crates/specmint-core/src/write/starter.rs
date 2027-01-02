use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::location::{entry_key, location_key};
use crate::plugin::OutputFile;
use crate::source::LoadedSchema;

use super::manifest_key;

const NOT_OURS: &str = "";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarterFile {
    pub option: String,
    pub folder: PathBuf,
    pub path: PathBuf,
    pub alternatives: Vec<PathBuf>,
    pub contents: String,
    pub needed: bool,
}

#[derive(Debug)]
struct Kept {
    keys: [PathBuf; 2],
    path: PathBuf,
    option: Option<String>,
}

impl Kept {
    fn new(path: PathBuf, option: Option<String>) -> Self {
        Self {
            keys: [entry_key(&path), location_key(&path)],
            path,
            option,
        }
    }
}

#[derive(Debug)]
struct Existing {
    name: String,
    path: PathBuf,
    created: String,
    untouched: bool,
}

impl Existing {
    fn new(name: String, path: PathBuf, created: String) -> Self {
        Self {
            untouched: hash_of(&path).is_some_and(|hash| hash == created),
            name,
            path,
            created,
        }
    }
}

#[derive(Debug, Default)]
pub struct Starters {
    kept: Vec<Kept>,
    missing: Vec<(String, PathBuf, String)>,
    existing: Vec<Existing>,
    pub warnings: Vec<String>,
}

impl Starters {
    pub fn find(
        output_dir: &Path,
        clean: bool,
        files: Vec<StarterFile>,
        recorded: &BTreeMap<String, String>,
    ) -> Self {
        let mut starters = Self::default();
        let output_key = location_key(output_dir);
        for file in files {
            let mut exists = false;
            for relative in std::iter::once(&file.path).chain(&file.alternatives) {
                let path = output_dir.join(relative);
                let kept = Kept::new(path.clone(), Some(file.option.clone()));
                if is_file_or_link(&path) {
                    exists = true;
                    if kept.keys[0].starts_with(&output_key) {
                        let name = manifest_key(relative);
                        let created = recorded.get(&name).cloned().unwrap_or_else(|| {
                            let pristine = LoadedSchema::hash_bytes(file.contents.as_bytes());
                            if hash_of(&path).as_ref() == Some(&pristine) {
                                pristine
                            } else {
                                NOT_OURS.to_string()
                            }
                        });
                        starters.existing.push(Existing::new(name, path, created));
                    }
                }
                starters.kept.push(kept);
            }
            if exists || !file.needed {
                continue;
            }
            let path = output_dir.join(&file.path);
            let key = entry_key(&path);
            if key.starts_with(&output_key)
                || key.starts_with(location_key(&output_dir.join(&file.folder)))
            {
                starters
                    .missing
                    .push((manifest_key(&file.path), path, file.contents));
            } else {
                starters.warnings.push(format!(
                    "{} names {}, which does not exist, and specmint writes a starter only inside the output folder; create it",
                    file.option,
                    path.display()
                ));
            }
        }
        starters.find_unused(output_dir, clean, recorded);
        starters
    }

    fn find_unused(&mut self, output_dir: &Path, clean: bool, recorded: &BTreeMap<String, String>) {
        for (name, created) in recorded {
            let path = output_dir.join(name);
            if self.holds(&path) || !is_file_or_link(&path) {
                continue;
            }
            let unused = Existing::new(name.clone(), path.clone(), created.clone());
            if !unused.untouched {
                if clean {
                    self.warnings.push(format!(
                        "{} is no longer used, and output.clean keeps it because you wrote or edited it; delete it by hand if you don't need it",
                        path.display()
                    ));
                }
                self.kept.push(Kept::new(path, None));
            }
            self.existing.push(unused);
        }
    }

    pub fn missing(&self) -> impl Iterator<Item = &PathBuf> {
        self.missing.iter().map(|(_, path, _)| path)
    }

    pub fn holds(&self, path: &Path) -> bool {
        !self.kept.is_empty() && {
            let key = entry_key(path);
            self.kept.iter().any(|kept| kept.keys.contains(&key))
        }
    }

    pub fn has_any_in(&self, dir: &Path) -> bool {
        !self.kept.is_empty() && {
            let dir = location_key(dir);
            self.kept.iter().any(|kept| {
                kept.keys.iter().any(|key| key.starts_with(&dir)) && is_file_or_link(&kept.path)
            })
        }
    }

    pub fn check(&self, output_dir: &Path, generated: &[OutputFile]) -> Result<()> {
        if self.kept.is_empty() {
            return Ok(());
        }
        let generated: BTreeSet<PathBuf> = generated
            .iter()
            .map(|file| entry_key(&output_dir.join(&file.relative_path)))
            .collect();
        let Some(kept) = self
            .kept
            .iter()
            .find(|kept| kept.keys.iter().any(|key| generated.contains(key)))
        else {
            return Ok(());
        };
        let path = kept.path.display();
        Err(Error::config(match &kept.option {
            Some(option) => format!(
                "{option} names {path}, which specmint generates itself; name a file of your own"
            ),
            None => format!(
                "specmint would overwrite {path}, which you wrote or edited as a custom options file; move or delete it"
            ),
        }))
    }

    pub fn write(&self) -> Result<Vec<PathBuf>> {
        let mut written = Vec::new();
        for (_, path, contents) in &self.missing {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            match std::fs::File::create_new(path) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
                Ok(mut file) => file.write_all(contents.as_bytes())?,
            }
            written.push(path.clone());
        }
        Ok(written)
    }

    pub fn record(&self) -> BTreeMap<String, String> {
        let created = self
            .missing
            .iter()
            .filter_map(|(name, path, _)| Some((name.clone(), hash_of(path)?)));
        self.existing
            .iter()
            .filter(|existing| is_file_or_link(&existing.path))
            .map(|existing| {
                let hash = hash_of(&existing.path)
                    .filter(|_| existing.untouched)
                    .unwrap_or_else(|| existing.created.clone());
                (existing.name.clone(), hash)
            })
            .chain(created)
            .collect()
    }
}

fn is_file_or_link(path: &Path) -> bool {
    path.is_file() || (path.is_symlink() && !path.exists())
}

fn hash_of(path: &Path) -> Option<String> {
    Some(LoadedSchema::hash_bytes(&std::fs::read(path).ok()?))
}
