use std::path::{Path, PathBuf};

use serde_json::json;
use tempfile::{TempDir, tempdir};

use specmint::generate::{ConfigSource, GenerateOptions, GenerateReport, generate};
use specmint::write::FileStatus;

const STARTER: &str = "gen/hooks/useCustomHookOptions.ts";

const MINE: &str = "export function useCustomHookOptions() {\n  return { staleTime: 1000 };\n}\n";

fn project(import_path: &str) -> TempDir {
    let dir = tempdir().unwrap();
    let petstore = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../specmint-core/tests/fixtures/petstore.openapi.yaml");
    std::fs::copy(petstore, dir.path().join("spec.yaml")).unwrap();
    write_config(
        dir.path(),
        json!({ "hooks": true, "customOptions": { "importPath": import_path } }),
    );
    dir
}

fn write_config(dir: &Path, react_query: serde_json::Value) {
    let config = json!({
        "input": "spec.yaml",
        "cache": { "dir": ".cache" },
        "output": { "path": "gen", "clean": true },
        "plugins": { "ts": true, "client": true, "reactQuery": react_query }
    });
    std::fs::write(dir.join("specmint.config.json"), config.to_string()).unwrap();
}

fn options(dir: &Path) -> GenerateOptions {
    GenerateOptions {
        config: ConfigSource::Path(dir.join("specmint.config.json")),
        input: None,
        plugins: specmint_plugins::builtin(),
        mode: None,
        plugin_filter: None,
        force: false,
        write_schema: None,
        dry_run: false,
    }
}

fn run(dir: &Path) -> GenerateReport {
    generate(options(dir)).unwrap()
}

fn status(report: &GenerateReport, dir: &Path, file: &str) -> Option<FileStatus> {
    report
        .files
        .iter()
        .find(|change| change.path == dir.join(file))
        .map(|change| change.status)
}

fn write(dir: &Path, file: &str, contents: &str) {
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

fn read(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file)).unwrap()
}

#[test]
fn a_missing_starter_is_written_once_without_a_banner() {
    let dir = project("./useCustomHookOptions");
    let report = run(dir.path());
    assert_eq!(
        status(&report, dir.path(), STARTER),
        Some(FileStatus::Created)
    );
    assert!(report.written.contains(&dir.path().join(STARTER)));
    assert!(read(dir.path(), STARTER).starts_with("import type { HookOptions }"));
    assert!(run(dir.path()).skipped);
}

#[test]
fn an_edited_starter_survives_a_clean_forced_and_changed_run() {
    let dir = project("./useCustomHookOptions");
    run(dir.path());
    write(dir.path(), STARTER, MINE);
    assert!(
        run(dir.path()).skipped,
        "the starter is not a generated file"
    );
    write(dir.path(), "gen/hooks/stale.ts", "export {};\n");

    let dry = generate(GenerateOptions {
        force: true,
        dry_run: true,
        ..options(dir.path())
    })
    .unwrap();
    assert_eq!(status(&dry, dir.path(), STARTER), None);
    assert_eq!(
        status(&dry, dir.path(), "gen/hooks/stale.ts"),
        Some(FileStatus::Removed)
    );

    let forced = generate(GenerateOptions {
        force: true,
        ..options(dir.path())
    })
    .unwrap();
    assert_eq!(status(&forced, dir.path(), STARTER), None);
    assert_eq!(read(dir.path(), STARTER), MINE);
    assert!(!dir.path().join("gen/hooks/stale.ts").exists());

    write_config(
        dir.path(),
        json!({ "suspense": true, "hooks": true, "customOptions": { "importPath": "./useCustomHookOptions" } }),
    );
    assert!(!run(dir.path()).skipped);
    assert_eq!(read(dir.path(), STARTER), MINE);
}

#[test]
fn a_clean_run_that_leaves_the_plugin_or_its_hooks_out_keeps_the_starter() {
    let dir = project("./useCustomHookOptions");
    run(dir.path());
    write(dir.path(), STARTER, MINE);
    generate(GenerateOptions {
        plugin_filter: Some(vec!["ts".to_string()]),
        ..options(dir.path())
    })
    .unwrap();
    assert!(!dir.path().join("gen/hooks/getPetById.ts").exists());
    assert_eq!(read(dir.path(), STARTER), MINE);

    write_config(
        dir.path(),
        json!({ "customOptions": { "importPath": "./useCustomHookOptions" } }),
    );
    run(dir.path());
    assert_eq!(read(dir.path(), STARTER), MINE);
}

#[test]
fn a_dry_run_lists_a_missing_starter_and_writes_nothing() {
    let dir = project("./useCustomHookOptions");
    let report = generate(GenerateOptions {
        dry_run: true,
        ..options(dir.path())
    })
    .unwrap();
    assert_eq!(
        status(&report, dir.path(), STARTER),
        Some(FileStatus::Created)
    );
    assert!(!dir.path().join("gen").exists());
}

#[test]
fn a_deleted_starter_is_written_again_by_an_otherwise_unchanged_run() {
    let dir = project("./useCustomHookOptions");
    run(dir.path());
    std::fs::remove_file(dir.path().join(STARTER)).unwrap();
    assert!(!run(dir.path()).skipped);
    assert!(dir.path().join(STARTER).is_file());
}

#[test]
fn a_module_with_another_extension_or_an_index_file_stands_in_for_the_starter() {
    for mine in ["gen/custom/options.tsx", "gen/custom/options/index.ts"] {
        let dir = project("../custom/options");
        write(dir.path(), mine, MINE);
        run(dir.path());
        assert_eq!(read(dir.path(), mine), MINE);
        assert!(!dir.path().join("gen/custom/options.ts").exists());
    }
}

#[test]
fn a_module_outside_the_output_folder_is_never_written_and_reported_when_missing() {
    let dir = project("../../src/options");
    let reported = |report: &GenerateReport| {
        report.warnings.iter().any(|warning| {
            warning.starts_with("plugins.reactQuery.customOptions.importPath names ")
                && warning.ends_with("which does not exist, and specmint writes a starter only inside the output folder; create it")
        })
    };
    let report = run(dir.path());
    assert!(reported(&report), "{:?}", report.warnings);
    assert!(!dir.path().join("src").exists());
    let again = run(dir.path());
    assert!(again.skipped && reported(&again));
    write(dir.path(), "src/options.ts", MINE);
    assert!(!reported(&run(dir.path())));
}

#[test]
fn an_import_path_naming_a_generated_file_is_a_config_error() {
    for import_path in ["../types", "./HookOptions.ts", "./index"] {
        let dir = project(import_path);
        let error = generate(options(dir.path())).unwrap_err().to_string();
        assert!(
            error.starts_with("config: plugins.reactQuery.customOptions.importPath names ")
                && error.ends_with("which specmint generates itself; name a file of your own"),
            "{error}"
        );
        assert!(!dir.path().join("gen").exists());
    }
}
