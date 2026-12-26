use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::{TempDir, tempdir};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../specmint-core/tests/fixtures")
        .join(name)
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run(cwd: &Path, args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_specmint"))
        .args(args)
        .current_dir(cwd)
        .env_remove("RUST_LOG")
        .output()
        .unwrap();
    Run {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

fn project(config: &str) -> TempDir {
    let dir = tempdir().unwrap();
    std::fs::copy(fixture("tiny.openapi.yaml"), dir.path().join("pets.yaml")).unwrap();
    std::fs::copy(
        fixture("parity.openapi.yaml"),
        dir.path().join("store.yaml"),
    )
    .unwrap();
    std::fs::write(dir.path().join("specmint.config.json"), config).unwrap();
    dir
}

const TWO: &str = r#"[
  {"name":"pets","input":"pets.yaml","cache":{"dir":".cache"},"output":{"path":"gen/pets"},"plugins":{"ts":true}},
  {"name":"store","input":"store.yaml","cache":{"dir":".cache"},"output":{"path":"gen/store"},"plugins":{"ts":true}}
]"#;

#[test]
fn an_array_config_generates_every_config_and_names_each_one() {
    let dir = project(TWO);

    let first = run(dir.path(), &["generate"]);

    assert_eq!(first.code, Some(0), "{}", first.stderr);
    assert_eq!(first.stdout, "gen/pets/types.ts\ngen/store/types.ts\n");
    assert_eq!(
        first.stderr,
        "specmint: generating pets\nspecmint: generating store\n"
    );
    let pets = std::fs::read_to_string(dir.path().join("gen/pets/types.ts")).unwrap();
    let store = std::fs::read_to_string(dir.path().join("gen/store/types.ts")).unwrap();
    assert_ne!(pets, store);
}

#[test]
fn configs_sharing_a_cache_folder_keep_their_own_run_hash() {
    let dir = project(TWO);
    run(dir.path(), &["generate"]);

    let second = run(dir.path(), &["generate"]);

    assert_eq!(second.code, Some(0));
    assert_eq!(second.stdout, "");
    assert_eq!(
        second.stderr.matches("(unchanged, skipped emit)").count(),
        2
    );
}

#[test]
fn a_failing_config_does_not_stop_the_others_and_fails_the_run() {
    let dir = project(
        r#"[
  {"name":"pets","input":"missing.yaml","output":{"path":"gen/pets"},"plugins":{"ts":true}},
  {"name":"store","input":"store.yaml","output":{"path":"gen/store"},"plugins":{"ts":true}}
]"#,
    );

    let result = run(dir.path(), &["generate"]);

    assert_eq!(result.code, Some(1));
    assert_eq!(result.stdout, "gen/store/types.ts\n");
    assert!(result.stderr.contains("error: pets: "), "{}", result.stderr);
}

#[test]
fn every_config_in_an_array_needs_a_name() {
    let dir = project(
        r#"[{"name":"pets","input":"pets.yaml","output":{"path":"a"}},{"input":"store.yaml","output":{"path":"b"}}]"#,
    );

    let result = run(dir.path(), &["generate"]);

    assert_eq!(result.code, Some(1));
    assert_eq!(
        result.stderr,
        "error: config: configs[1] needs a name: every config in an array has a unique `name`\n"
    );
}

#[test]
fn names_in_an_array_are_unique() {
    let dir = project(
        r#"[{"name":"api","input":"pets.yaml","output":{"path":"a"}},{"name":"api","input":"store.yaml","output":{"path":"b"}}]"#,
    );

    let result = run(dir.path(), &["generate"]);

    assert_eq!(result.code, Some(1));
    assert_eq!(
        result.stderr,
        "error: config: configs[1] has the name `api`, which configs[0] already uses\n"
    );
}

#[test]
fn configs_writing_to_overlapping_folders_are_a_config_error() {
    let dir = project(
        r#"[{"name":"pets","input":"pets.yaml","output":{"path":"gen"},"plugins":{"ts":true}},{"name":"store","input":"store.yaml","output":{"path":"gen/store"},"plugins":{"ts":true}}]"#,
    );

    let result = run(dir.path(), &["generate"]);

    assert_eq!(result.code, Some(1));
    assert!(
        result.stderr.starts_with(
            "error: config: the configs `pets` and `store` write to overlapping output folders"
        ),
        "{}",
        result.stderr
    );
    assert!(!dir.path().join("gen").exists());
}

#[test]
fn an_empty_array_is_a_config_error() {
    let dir = project("[]");

    let result = run(dir.path(), &["generate"]);

    assert_eq!(result.code, Some(1));
    assert_eq!(
        result.stderr,
        "error: config: the config array has no configs\n"
    );
}

#[test]
fn validate_checks_every_config_in_an_array() {
    let dir = project(TWO);

    let result = run(dir.path(), &["validate"]);

    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(
        result.stdout,
        "specmint: pets: pets.yaml is valid\nspecmint: store: store.yaml is valid\n"
    );
}
