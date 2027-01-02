use std::path::Path;

use crate::config::OutputConfig;
use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    root: String,
    parts: Vec<String>,
}

impl Place {
    fn of(path: &str) -> Self {
        let (root, rest) = split_root(path);
        Self {
            root,
            parts: collapsed(&[], rest),
        }
    }

    fn of_output(output: &OutputConfig) -> Self {
        let written = output.path.to_string_lossy();
        if is_absolute(&written) {
            return Self::of(&written);
        }
        let folder = if written.is_empty() {
            Path::new(".")
        } else {
            &output.path
        };
        let path = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
        Self::of(&path.to_string_lossy())
    }

    fn within(&self, output: &Self) -> Self {
        let (root, base) = if self.root.is_empty() {
            (&output.root, output.parts.as_slice())
        } else if self.root == "/" {
            (&output.root, [].as_slice())
        } else {
            (&self.root, [].as_slice())
        };
        let mut parts = base.to_vec();
        for part in &self.parts {
            step(&mut parts, part);
        }
        if !root.is_empty() {
            parts.retain(|part| part != "..");
        }
        Self {
            root: root.clone(),
            parts,
        }
    }

    fn leaves_output(&self) -> bool {
        !self.root.is_empty() || self.parts.first().is_some_and(|part| part == "..")
    }

    fn write(&self) -> String {
        format!("{}{}", self.root, self.parts.join("/"))
    }
}

fn split_root(path: &str) -> (String, &str) {
    let is_separator = |c: char| c == '/' || c == '\\';
    let mut chars = path.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some(drive), Some(':'), Some(slash))
            if drive.is_ascii_alphabetic() && is_separator(slash) =>
        {
            (format!("{}:/", drive.to_ascii_uppercase()), &path[3..])
        }
        (Some('\\'), Some('\\'), _) => ("//".to_string(), &path[2..]),
        (Some(first), _, _) if is_separator(first) => ("/".to_string(), &path[1..]),
        _ => (String::new(), path),
    }
}

fn is_absolute(path: &str) -> bool {
    !split_root(path).0.is_empty()
}

fn step(parts: &mut Vec<String>, part: &str) {
    match part {
        "" | "." => {}
        ".." if parts.last().is_some_and(|last| last != "..") => {
            parts.pop();
        }
        part => parts.push(part.to_string()),
    }
}

fn collapsed(base: &[String], path: &str) -> Vec<String> {
    let mut parts = base.to_vec();
    for part in path.split(['/', '\\']) {
        step(&mut parts, part);
    }
    parts
}

pub(crate) fn file_key(output: &OutputConfig, path: &str) -> String {
    Place::of(path).within(&Place::of_output(output)).write()
}

pub fn from_output(output: &OutputConfig, path: &str) -> String {
    let written = Place::of(path);
    if !written.leaves_output() {
        return written.write();
    }
    let folder = Place::of_output(output);
    let place = written.within(&folder);
    match place.parts.strip_prefix(folder.parts.as_slice()) {
        Some(inside) if place.root == folder.root => inside.join("/"),
        _ if written.root.is_empty() => written.write(),
        _ => place.write(),
    }
}

pub fn path_between(output: &OutputConfig, from_file: &str, to: &str) -> String {
    let from = from_output(output, from_file);
    let to = from_output(output, to);
    let mut from = Place::of(&from);
    let mut to = Place::of(&to);
    if from.leaves_output() || to.leaves_output() {
        let folder = Place::of_output(output);
        from = from.within(&folder);
        to = to.within(&folder);
    }
    if from.root != to.root {
        return to.write();
    }
    from.parts.pop();
    let shared = from
        .parts
        .iter()
        .zip(&to.parts)
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts = vec![".."; from.parts.len() - shared];
    if parts.is_empty() {
        parts.push(".");
    }
    parts.extend(to.parts[shared..].iter().map(String::as_str));
    parts.join("/")
}

pub fn check_file_path(plugin: &str, path: &str) -> Result<()> {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    if Path::new(name)
        .extension()
        .is_some_and(|extension| extension == "ts" || extension == "mts")
    {
        return Ok(());
    }
    Err(Error::config(format!(
        "plugins.{plugin}.output.path is one file, so it must end in `.ts` or `.mts`, but it is `{path}`"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn between(folder: &str, from: &str, to: &str) -> String {
        path_between(&OutputConfig::new(folder), from, to)
    }

    fn placed(folder: &str, path: &str) -> String {
        from_output(&OutputConfig::new(folder), path)
    }

    #[test]
    fn an_absolute_path_in_the_output_folder_is_placed_like_the_relative_one() {
        for (folder, path, relative) in [
            ("/repo/gen", "/repo/gen/a/types.ts", "a/types.ts"),
            ("/repo/gen/", "/repo/./gen//a/../types.ts", "types.ts"),
            ("/repo/gen", "/repo/gen", ""),
            ("C:\\repo\\gen", "C:\\repo\\gen\\a\\types.ts", "a/types.ts"),
            ("C:\\repo\\gen", "c:/repo/gen/a/types.ts", "a/types.ts"),
            ("C:\\repo\\gen", "\\repo\\gen\\types.ts", "types.ts"),
            (
                "\\\\host\\share\\gen",
                "\\\\host\\share\\gen\\types.ts",
                "types.ts",
            ),
            ("/repo/gen", "./a//types.ts", "a/types.ts"),
            ("/repo/gen", "../types.ts", "../types.ts"),
            ("/repo/gen", "a/../types.ts", "types.ts"),
            ("/repo/gen", "../gen/a/types.ts", "a/types.ts"),
            ("/repo/gen", "../gen", ""),
        ] {
            assert_eq!(placed(folder, path), relative, "{path} from {folder}");
        }
    }

    #[test]
    fn an_absolute_path_outside_the_output_folder_stays_absolute() {
        for (folder, path, kept) in [
            ("/repo/gen", "/repo/generated/a.ts", "/repo/generated/a.ts"),
            ("/repo/gen", "/repo/gen/../a.ts", "/repo/a.ts"),
            ("C:\\repo\\gen", "C:\\repo\\api\\", "C:/repo/api"),
            ("C:\\repo\\gen", "d:\\repo\\gen\\a.ts", "D:/repo/gen/a.ts"),
        ] {
            assert_eq!(placed(folder, path), kept, "{path} from {folder}");
        }
    }

    #[test]
    fn a_file_has_one_key_however_its_path_is_written() {
        let key = |path: &str| file_key(&OutputConfig::new("/repo/gen"), path);
        for path in ["a.ts", "./x/../a.ts", "../gen/a.ts", "/repo/gen/a.ts"] {
            assert_eq!(key(path), "/repo/gen/a.ts", "{path}");
        }
        for path in ["../api/a.ts", "../x/../api//a.ts", "/repo/api/a.ts"] {
            assert_eq!(key(path), "/repo/api/a.ts", "{path}");
        }
    }

    #[test]
    fn absolute_paths_give_the_imports_of_their_relative_ones() {
        for (root, separator) in [("/repo", "/"), ("C:\\repo", "\\")] {
            let folder = format!("{root}{separator}gen");
            for (from, to, import) in [
                ("factories.ts", "a/types.ts", "./a/types.ts"),
                ("clients/getTree.ts", "a/types.ts", "../a/types.ts"),
                ("f/factories.ts", "types.ts", "../types.ts"),
                ("a/zod.ts", "a/types.ts", "./types.ts"),
                ("factories.ts", "../shared/types.ts", "../shared/types.ts"),
                ("../api/getTree.ts", "types.ts", "../gen/types.ts"),
                (
                    "../api/getTree.ts",
                    "../shared/types.ts",
                    "../shared/types.ts",
                ),
            ] {
                let absolute = |path: &str| {
                    let path = match path.strip_prefix("../") {
                        Some(outside) => format!("{root}/{outside}"),
                        None => format!("{folder}/{path}"),
                    };
                    path.replace('/', separator)
                };
                for from in [from.to_string(), absolute(from)] {
                    for to in [to.to_string(), absolute(to)] {
                        assert_eq!(between(&folder, &from, &to), import, "{from} to {to}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_file_on_another_drive_is_imported_by_its_absolute_path() {
        assert_eq!(
            between("C:\\repo\\gen", "factories.ts", "D:\\types\\types.ts"),
            "D:/types/types.ts"
        );
        assert_eq!(
            super::super::import_between(
                &OutputConfig::new("C:\\repo\\gen"),
                "factories.ts",
                "D:\\types\\types.ts"
            ),
            "D:/types/types"
        );
    }

    #[test]
    fn a_relative_output_folder_is_found_from_the_working_directory() {
        let here = std::env::current_dir().unwrap();
        for folder in ["", ".", "./", "gen", "../gen"] {
            let output = OutputConfig::new(folder);
            let inside = here.join(folder).join("a/types.ts");
            assert_eq!(
                from_output(&output, &inside.to_string_lossy()),
                "a/types.ts"
            );
            let outside = here.join(folder).join("../shared/types.ts");
            let outside = outside.to_string_lossy();
            assert_eq!(
                file_key(&output, &outside),
                file_key(&output, "../shared/types.ts"),
                "{folder}"
            );
            assert_eq!(
                path_between(&output, "index.ts", "../shared/types.ts"),
                "../shared/types.ts",
                "{folder}"
            );
            assert_eq!(
                path_between(&output, &outside, "types.ts"),
                path_between(&output, "../shared/types.ts", "types.ts"),
                "{folder}"
            );
        }
    }

    #[test]
    fn a_file_path_must_name_a_ts_or_mts_file() {
        for path in [
            "types.ts",
            "types.mts",
            "a/types.d.ts",
            "C:\\gen\\types.mts",
        ] {
            assert!(check_file_path("ts", path).is_ok(), "{path}");
        }
        for path in [
            "a/types",
            "types.cts",
            "types.tsx",
            "a/",
            "a/.ts",
            "a/.mts",
            "",
        ] {
            let error = check_file_path("ts", path).unwrap_err().to_string();
            assert!(error.contains("plugins.ts.output.path"), "{error}");
            assert!(error.contains(&format!("`{path}`")), "{error}");
        }
    }
}
