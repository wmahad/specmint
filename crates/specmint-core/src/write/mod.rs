use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Serialize;

use crate::config::OutputConfig;
use crate::error::{Error, Result};
use crate::plugin::OutputFile;
use crate::source::{FileHashes, LoadedSchema};

const PRESERVE_NAMES: &[&str] = &[".gitkeep"];

pub fn write_outputs(output_dir: &Path, clean: bool, files: &[OutputFile]) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(output_dir)?;

    if clean {
        clean_dir(output_dir)?;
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

fn clean_dir(dir: &Path) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if PRESERVE_NAMES.contains(&name.as_ref()) {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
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
        removed_files(output_dir, true, &generated, &mut removed)?;
        removed.sort();
        changes.extend(removed.into_iter().map(|path| FileChange {
            path,
            status: FileStatus::Removed,
        }));
    }
    Ok(changes)
}

fn removed_files(
    dir: &Path,
    top: bool,
    generated: &std::collections::BTreeSet<PathBuf>,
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
            removed_files(&path, false, generated, removed)?;
        } else if !generated.contains(&path) {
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

pub fn relative_import(output: &OutputConfig, file: &str) -> String {
    import_between(output, "", file)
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
    import_specifier(output, &path_between(output, from_file, to_file))
}

pub fn path_between(output: &OutputConfig, from_file: &str, to: &str) -> String {
    let leaves_root = path_parts(&[], from_file)
        .first()
        .is_some_and(|part| part == "..");
    let root = if leaves_root {
        let path = std::path::absolute(&output.path).unwrap_or_else(|_| output.path.clone());
        path_parts(&[], &path.to_string_lossy())
    } else {
        Vec::new()
    };
    let mut from = path_parts(&root, from_file);
    from.pop();
    let to = path_parts(&root, to);
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts = vec![".."; from.len() - shared];
    if parts.is_empty() {
        parts.push(".");
    }
    parts.extend(to[shared..].iter().map(String::as_str));
    parts.join("/")
}

fn path_parts(base: &[String], path: &str) -> Vec<String> {
    let mut parts = base.to_vec();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| last != "..") => {
                parts.pop();
            }
            part => parts.push(part.to_string()),
        }
    }
    parts
}

pub fn import_specifier(output: &OutputConfig, specifier: &str) -> String {
    if !specifier.starts_with("./") && !specifier.starts_with("../") {
        return specifier.to_string();
    }
    let bare = specifier
        .strip_suffix(".ts")
        .or_else(|| specifier.strip_suffix(".js"))
        .unwrap_or(specifier);
    format!("{bare}{}", output.extension.ts.as_str())
}
