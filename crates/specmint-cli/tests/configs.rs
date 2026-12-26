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

const TYPE_IDS_NOTE: &str = "array items are nullable, so the array can hold `null` entries; if the array itself can be null, put `nullable: true` on the array instead of on its `items` (at components.schemas.Entity.properties.type_ids.items)";

#[test]
fn an_array_config_generates_every_config_and_names_each_one() {
    let dir = project(TWO);

    let first = run(dir.path(), &["generate"]);

    assert_eq!(first.code, Some(0), "{}", first.stderr);
    assert_eq!(first.stdout, "gen/pets/types.ts\ngen/store/types.ts\n");
    assert_eq!(
        first.stderr,
        format!("specmint: generating pets\nspecmint: generating store\nnote: {TYPE_IDS_NOTE}\n")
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

fn pair(first: &str, second: &str) -> String {
    format!(
        r#"[{{"name":"pets","input":"pets.yaml","cache":{{"dir":".cache"}},"output":{{"path":"{first}"}},"plugins":{{"ts":true}}}},{{"name":"store","input":"store.yaml","cache":{{"dir":".cache"}},"output":{{"path":"{second}"}},"plugins":{{"ts":true}}}}]"#
    )
}

fn assert_overlap(dir: &Path) {
    let result = run(dir, &["generate"]);

    assert_eq!(result.code, Some(1), "{}", result.stderr);
    assert!(
        result.stderr.starts_with(
            "error: config: the configs `pets` and `store` write to overlapping output folders"
        ),
        "{}",
        result.stderr
    );
    assert_eq!(result.stdout, "");
}

#[test]
fn output_folders_that_meet_through_dot_dot_overlap() {
    assert_overlap(project(&pair("gen/a", "gen/x/../a")).path());
    assert_overlap(project(&pair("gen/a", "gen/a/../../gen")).path());
}

#[test]
fn output_folders_that_only_look_nested_through_dot_dot_do_not_overlap() {
    let dir = project(&pair("gen/a", "gen/a/../b"));

    let result = run(dir.path(), &["generate"]);

    assert_eq!(result.code, Some(0), "{}", result.stderr);
}

#[cfg(unix)]
#[test]
fn output_folders_that_meet_through_a_symlink_overlap() {
    use std::os::unix::fs::symlink;

    let existing = project(&pair("real/out", "link/out"));
    std::fs::create_dir(existing.path().join("real")).unwrap();
    symlink("real", existing.path().join("link")).unwrap();
    assert_overlap(existing.path());

    let dangling = project(&pair("real/out", "link"));
    symlink("real/out", dangling.path().join("link")).unwrap();
    assert_overlap(dangling.path());

    let parent = project(&pair("real", "link/.."));
    std::fs::create_dir_all(parent.path().join("real/sub")).unwrap();
    symlink("real/sub", parent.path().join("link")).unwrap();
    assert_overlap(parent.path());
}

#[test]
fn output_folders_that_differ_by_case_overlap_where_the_filesystem_ignores_case() {
    for (first, second) in [("cs/out", "CS/Out"), ("fresh", "FRESH/sub")] {
        let dir = project(&pair(first, second));
        let insensitive = dir.path().join("PETS.YAML").exists();

        if insensitive {
            assert_overlap(dir.path());
        } else {
            let result = run(dir.path(), &["generate"]);
            assert_eq!(result.code, Some(0), "{}", result.stderr);
        }
    }
}

#[test]
fn a_one_element_array_and_a_named_object_are_logged_by_name() {
    let one = r#"{"name":"pets","input":"pets.yaml","cache":{"dir":".cache"},"output":{"path":"gen"},"plugins":{"ts":true}}"#;
    for config in [format!("[{one}]"), one.to_owned()] {
        let dir = project(&config);

        let generated = run(dir.path(), &["generate"]);
        let checked = run(dir.path(), &["validate"]);

        assert_eq!(generated.stderr, "specmint: generating pets\n");
        assert_eq!(checked.stdout, "specmint: pets: pets.yaml is valid\n");
    }
}

#[test]
fn write_schema_writes_one_file_per_name() {
    let dir = project(TWO);

    let result = run(
        dir.path(),
        &["generate", "--write-schema", "out/schema.yaml"],
    );

    assert_eq!(result.code, Some(0), "{}", result.stderr);
    for (written, spec) in [
        ("out/schema.pets.yaml", "pets.yaml"),
        ("out/schema.store.yaml", "store.yaml"),
    ] {
        assert_eq!(
            std::fs::read(dir.path().join(written)).unwrap(),
            std::fs::read(dir.path().join(spec)).unwrap()
        );
    }
    assert!(!dir.path().join("out/schema.yaml").exists());
}

#[test]
fn write_schema_keeps_a_name_with_separators_inside_the_folder() {
    let dir = project(
        r#"[{"name":"a/b\\c%","input":"pets.yaml","output":{"path":"a"},"plugins":{"ts":true}},{"name":"store","input":"store.yaml","output":{"path":"b"},"plugins":{"ts":true}}]"#,
    );

    let result = run(dir.path(), &["generate", "--write-schema", "schema"]);

    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert!(dir.path().join("schema.a%2Fb%5Cc%25").exists());
}

#[test]
fn write_schema_rejects_names_that_differ_only_by_case() {
    let dir = project(
        r#"[{"name":"api","input":"pets.yaml","output":{"path":"a"},"plugins":{"ts":true}},{"name":"API","input":"store.yaml","output":{"path":"b"},"plugins":{"ts":true}}]"#,
    );

    let result = run(dir.path(), &["generate", "--write-schema", "schema.yaml"]);

    assert_eq!(result.code, Some(1));
    assert_eq!(
        result.stderr,
        "error: config: --write-schema writes one file per config name, and `api` and `API` differ only by case\n"
    );
}
