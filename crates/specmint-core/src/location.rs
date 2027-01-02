use std::fs::Metadata;
use std::path::{Component, Path, PathBuf};

const LINK_HOPS: u8 = 40;

pub(crate) fn folders_overlap(first: &Path, second: &Path) -> bool {
    let (mut first, mut second) = (real_location(first), real_location(second));
    if ignores_case(&first) || ignores_case(&second) {
        first = lowercase(&first);
        second = lowercase(&second);
    }
    first.starts_with(&second) || second.starts_with(&first)
}

pub(crate) fn location_key(path: &Path) -> PathBuf {
    without_case(real_location(path))
}

pub(crate) fn entry_key(path: &Path) -> PathBuf {
    let Some(name) = path.file_name() else {
        return location_key(path);
    };
    let folder = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    without_case(real_location(folder).join(name))
}

fn without_case(path: PathBuf) -> PathBuf {
    if ignores_case(&path) {
        lowercase(&path)
    } else {
        path
    }
}

fn real_location(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut real = PathBuf::new();
    for component in absolute.components() {
        follow(&mut real, component, 0);
    }
    real
}

fn follow(real: &mut PathBuf, component: Component<'_>, hops: u8) {
    match component {
        Component::CurDir => {}
        Component::ParentDir => {
            real.pop();
        }
        Component::Prefix(_) | Component::RootDir => real.push(component),
        Component::Normal(name) => {
            real.push(name);
            if hops < LINK_HOPS
                && let Ok(target) = std::fs::read_link(&*real)
            {
                real.pop();
                for component in target.components() {
                    follow(real, component, hops + 1);
                }
            }
        }
    }
}

fn lowercase(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_lowercase())
}

fn ignores_case(path: &Path) -> bool {
    path.ancestors()
        .find_map(|ancestor| {
            let name = ancestor.file_name()?.to_str()?;
            let swapped: String = name.chars().map(swap_case).collect();
            if swapped == name {
                return None;
            }
            let metadata = std::fs::metadata(ancestor).ok()?;
            let other = std::fs::metadata(ancestor.with_file_name(swapped));
            Some(other.is_ok_and(|other| same_file(&metadata, &other)))
        })
        .unwrap_or(cfg!(any(windows, target_os = "macos")))
}

fn swap_case(c: char) -> char {
    if c.is_ascii_lowercase() {
        c.to_ascii_uppercase()
    } else {
        c.to_ascii_lowercase()
    }
}

#[cfg(unix)]
fn same_file(first: &Metadata, second: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    first.dev() == second.dev() && first.ino() == second.ino()
}

#[cfg(not(unix))]
fn same_file(_first: &Metadata, _second: &Metadata) -> bool {
    true
}
