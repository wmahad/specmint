use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::json;
use tempfile::tempdir;

const FOLDERS: [&str; 5] = [".", "./", "gen", "../gen", "absolute"];

fn files_in(folder: &Path, root: &Path, found: &mut BTreeMap<PathBuf, String>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_in(&path, root, found);
        } else if path.extension().is_some_and(|extension| extension == "ts") {
            let contents = std::fs::read_to_string(&path).unwrap();
            found.insert(path.strip_prefix(root).unwrap().to_path_buf(), contents);
        }
    }
}

fn generate(folder: &str, paths: &[(&str, &str, bool)]) -> (Output, BTreeMap<PathBuf, String>) {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let app = root.join("app");
    std::fs::create_dir(&app).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../specmint-core/tests/fixtures/tiny.openapi.yaml");
    std::fs::copy(fixture, app.join("spec.yaml")).unwrap();
    let output = match folder {
        "absolute" => app.join("deep").to_string_lossy().into_owned(),
        relative => relative.to_string(),
    };
    let plugins: serde_json::Map<_, _> = paths
        .iter()
        .map(|(plugin, path, is_absolute)| {
            let path = if *is_absolute {
                app.join(&output).join(path)
            } else {
                PathBuf::from(path)
            };
            (plugin.to_string(), json!({ "output": { "path": path } }))
        })
        .collect();
    let config = json!({
        "input": "spec.yaml",
        "cache": { "dir": ".cache" },
        "output": { "path": output, "defaultBanner": false, "barrel": { "type": "named" } },
        "plugins": plugins,
    });
    std::fs::write(app.join("specmint.config.json"), config.to_string()).unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_specmint"))
        .args(["generate", "--config", "specmint.config.json"])
        .current_dir(&app)
        .env_remove("RUST_LOG")
        .output()
        .unwrap();
    let mut files = BTreeMap::new();
    files_in(&root, &root, &mut files);
    (run, files)
}

#[test]
fn absolute_plugin_paths_write_the_files_of_the_relative_ones_from_any_output_folder() {
    for folder in FOLDERS {
        for [types, zod, client] in [
            ["a/types.ts", "zod.ts", "api"],
            ["../shared/types.ts", "../shared/zod.ts", "../api"],
            ["types.ts", "../shared/zod.ts", "../api"],
        ] {
            let [relative, absolute] = [false, true].map(|is_absolute| {
                let paths = [("ts", types), ("zod", zod), ("client", client)]
                    .map(|(plugin, path)| (plugin, path, is_absolute));
                let (run, files) = generate(folder, &paths);
                assert!(run.status.success(), "{folder}: {run:?}");
                files
            });
            assert!(!relative.is_empty());
            assert_eq!(relative, absolute, "{folder}: {types}");
        }
    }
}

#[test]
fn a_client_beside_the_project_folder_imports_types_by_the_shortest_path() {
    for is_absolute in [false, true] {
        let paths = [("ts", "types.ts", false), ("client", "../api", is_absolute)];
        let (_, files) = generate(".", &paths);
        let imports: Vec<&str> = files
            .iter()
            .filter(|(path, _)| path.starts_with("api"))
            .flat_map(|(_, contents)| contents.lines())
            .filter(|line| line.contains("/types'") && line.contains("'../"))
            .collect();
        assert!(!imports.is_empty());
        for import in imports {
            assert!(import.contains("from '../app/types'"), "{import}");
        }
        assert!(files[Path::new("app/index.ts")].contains("from '../api/index'"));
    }
}

#[test]
fn two_plugins_writing_one_file_are_an_error_from_any_output_folder() {
    for folder in FOLDERS {
        for file in ["x.ts", "../x.ts"] {
            for is_absolute in [true, false] {
                let paths = [("ts", file, is_absolute), ("zod", file, !is_absolute)];
                let (run, files) = generate(folder, &paths);
                let error = String::from_utf8(run.stderr).unwrap();
                assert!(!run.status.success(), "{folder}: {file}");
                assert!(
                    error.contains("plugins.ts and plugins.zod both write"),
                    "{error}"
                );
                assert!(files.is_empty(), "{folder}: {file}");
            }
        }
    }
}
