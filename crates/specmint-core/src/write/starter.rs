use std::collections::BTreeSet;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::location::location_key;
use crate::plugin::OutputFile;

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
    key: PathBuf,
    path: PathBuf,
    option: String,
}

#[derive(Debug, Default)]
pub struct Starters {
    kept: Vec<Kept>,
    missing: Vec<(PathBuf, String)>,
    pub warnings: Vec<String>,
}

impl Starters {
    pub fn find(output_dir: &Path, files: Vec<StarterFile>) -> Self {
        let mut starters = Self::default();
        for file in files {
            let path = output_dir.join(&file.path);
            let mut exists = false;
            for candidate in std::iter::once(&file.path).chain(&file.alternatives) {
                let candidate = output_dir.join(candidate);
                exists |= candidate.is_file();
                starters.kept.push(Kept {
                    key: location_key(&candidate),
                    path: candidate,
                    option: file.option.clone(),
                });
            }
            if exists || !file.needed {
                continue;
            }
            let key = location_key(&path);
            if key.starts_with(location_key(output_dir))
                || key.starts_with(location_key(&output_dir.join(&file.folder)))
            {
                starters.missing.push((path, file.contents));
            } else {
                starters.warnings.push(format!(
                    "{} names {}, which does not exist, and specmint writes a starter only inside the output folder; create it",
                    file.option,
                    path.display()
                ));
            }
        }
        starters
    }

    pub fn missing(&self) -> impl Iterator<Item = &PathBuf> {
        self.missing.iter().map(|(path, _)| path)
    }

    pub fn holds(&self, path: &Path) -> bool {
        !self.kept.is_empty() && {
            let key = location_key(path);
            self.kept.iter().any(|kept| kept.key == key)
        }
    }

    pub fn has_any_in(&self, dir: &Path) -> bool {
        !self.kept.is_empty() && {
            let key = location_key(dir);
            self.kept
                .iter()
                .any(|kept| kept.key.starts_with(&key) && kept.path.is_file())
        }
    }

    pub fn check(&self, output_dir: &Path, generated: &[OutputFile]) -> Result<()> {
        if self.kept.is_empty() {
            return Ok(());
        }
        let generated: BTreeSet<PathBuf> = generated
            .iter()
            .map(|file| location_key(&output_dir.join(&file.relative_path)))
            .collect();
        match self.kept.iter().find(|kept| generated.contains(&kept.key)) {
            None => Ok(()),
            Some(kept) => Err(Error::config(format!(
                "{} names {}, which specmint generates itself; name a file of your own",
                kept.option,
                kept.path.display()
            ))),
        }
    }

    pub fn write(&self) -> Result<Vec<PathBuf>> {
        let mut written = Vec::new();
        for (path, contents) in &self.missing {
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
}
