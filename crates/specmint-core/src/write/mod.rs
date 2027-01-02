mod place;
mod starter;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Serialize;

use crate::config::{ImportExtension, OutputConfig};
use crate::error::{Error, Result};
use crate::plugin::OutputFile;
use crate::source::{FileHashes, LoadedSchema};

pub use starter::{StarterFile, Starters};

pub(crate) use place::file_key;
pub use place::{check_file_path, from_output, path_between};

const PRESERVE_NAMES: &[&str] = &[".gitkeep"];

pub fn write_outputs(
    output_dir: &Path,
    clean: bool,
    files: &[OutputFile],
    starters: &Starters,
) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(output_dir)?;

    if clean {
        clean_dir(output_dir, true, starters)?;
    }

    let mut written = Vec::new();
    for file in files {
        let path = output_dir.join(&file.relative_path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, &file.contents)?;
        written.push(path);
    }
    Ok(written)
}

fn clean_dir(dir: &Path, top: bool, starters: &Starters) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if top && PRESERVE_NAMES.contains(&name.as_ref()) {
            continue;
        }
        let path = entry.path();
        if starters.holds(&path) {
            continue;
        }
        if path.is_dir() && starters.has_any_in(&path) {
            if entry.file_type()?.is_dir() {
                clean_dir(&path, false, starters)?;
            }
        } else if path.is_dir() {
            std::fs::remove_dir_all(&path).map_err(|e| {
                Error::Other(anyhow::anyhow!("failed to remove {}: {e}", path.display()))
            })?;
        } else {
            std::fs::remove_file(&path)?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum FileStatus {
    Created,
    Changed,
    Unchanged,
    Removed,
}

impl FileStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Changed => "changed",
            Self::Unchanged => "unchanged",
            Self::Removed => "removed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: PathBuf,
    pub status: FileStatus,
}

pub fn manifest_key(relative: &Path) -> String {
    relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn compare_outputs(
    output_dir: &Path,
    clean: bool,
    files: &[OutputFile],
    manifest: &BTreeMap<String, FileHashes>,
    starters: &Starters,
) -> Result<Vec<FileChange>> {
    let mut changes = Vec::new();
    for file in files {
        let path = output_dir.join(&file.relative_path);
        let status = match std::fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => FileStatus::Created,
            Err(e) => return Err(e.into()),
            Ok(on_disk) => {
                let generated = LoadedSchema::hash_bytes(file.contents.as_bytes());
                let recorded = manifest.get(&manifest_key(&file.relative_path));
                let same_as_recorded = recorded.is_some_and(|hashes| {
                    hashes.generated == generated
                        && hashes.written == LoadedSchema::hash_bytes(&on_disk)
                });
                if same_as_recorded || on_disk == file.contents.as_bytes() {
                    FileStatus::Unchanged
                } else {
                    FileStatus::Changed
                }
            }
        };
        changes.push(FileChange { path, status });
    }
    if clean {
        let generated: std::collections::BTreeSet<PathBuf> = files
            .iter()
            .map(|file| output_dir.join(&file.relative_path))
            .collect();
        let mut removed = Vec::new();
        removed_files(output_dir, true, &generated, starters, &mut removed)?;
        removed.sort();
        changes.extend(removed.into_iter().map(|path| FileChange {
            path,
            status: FileStatus::Removed,
        }));
    }
    changes.extend(starters.missing().map(|path| FileChange {
        path: path.clone(),
        status: FileStatus::Created,
    }));
    Ok(changes)
}

fn removed_files(
    dir: &Path,
    top: bool,
    generated: &std::collections::BTreeSet<PathBuf>,
    starters: &Starters,
    removed: &mut Vec<PathBuf>,
) -> Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        if top && PRESERVE_NAMES.contains(&name.to_string_lossy().as_ref()) {
            continue;
        }
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            removed_files(&path, false, generated, starters, removed)?;
        } else if !generated.contains(&path)
            && !starters.holds(&path)
            && !starters.has_any_in(&path)
        {
            removed.push(path);
        }
    }
    Ok(())
}

pub fn outputs_exist(output_dir: &Path, relative_files: &[PathBuf]) -> bool {
    relative_files
        .iter()
        .all(|rel| output_dir.join(rel).is_file())
}

pub fn file_in(dir: &str, name: &str) -> String {
    let dir = dir.trim_end_matches('/');
    if dir.is_empty() || dir == "." {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

pub fn import_between(output: &OutputConfig, from_file: &str, to_file: &str) -> String {
    with_extension(output, &path_between(output, from_file, to_file))
}

pub fn import_specifier(output: &OutputConfig, specifier: &str) -> String {
    if !specifier.starts_with("./") && !specifier.starts_with("../") {
        return specifier.to_string();
    }
    with_extension(output, specifier)
}

fn with_extension(output: &OutputConfig, specifier: &str) -> String {
    if let Some(bare) = specifier
        .strip_suffix(".mts")
        .or_else(|| specifier.strip_suffix(".mjs"))
    {
        return match output.extension.ts {
            ImportExtension::None => specifier.to_string(),
            ImportExtension::Js => format!("{bare}.mjs"),
            ImportExtension::Ts => format!("{bare}.mts"),
        };
    }
    let bare = specifier
        .strip_suffix(".ts")
        .or_else(|| specifier.strip_suffix(".js"))
        .unwrap_or(specifier);
    format!("{bare}{}", output.extension.ts.as_str())
}
