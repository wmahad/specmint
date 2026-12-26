use std::path::{Path, PathBuf};

use crate::config::OutputConfig;
use crate::error::{Error, Result};
use crate::plugin::OutputFile;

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
    let parts = |path: &str| -> Vec<String> {
        path.split(['/', '\\'])
            .filter(|part| !part.is_empty() && *part != ".")
            .map(str::to_string)
            .collect()
    };
    let mut from = parts(from_file);
    from.pop();
    let to = parts(to_file);
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let ups = from.len() - shared;
    let rest = to[shared..].join("/");
    let specifier = if ups == 0 {
        format!("./{rest}")
    } else {
        format!("{}{rest}", "../".repeat(ups))
    };
    import_specifier(output, &specifier)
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
