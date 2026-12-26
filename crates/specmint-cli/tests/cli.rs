use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::{TempDir, tempdir};

const DUPLICATE: &str = r#"duplicate operationId `listPets` (at paths["/owners"].get.operationId)"#;
const DANGLING: &str = r#"unresolved $ref `#/components/schemas/Owner` (no components/schemas/Owner) (at paths["/owners"].get.responses["200"].content["application/json"].schema)"#;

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

const PETS_RENAMES: &str = concat!(
    r#"note: the status 200 response type of operation `listPets` and the status 200 response type of operation `listPets` both name the identifier `ListPetsStatus200`; the latter is emitted as `ListPetsStatus200_2` (at paths["/owners"].get)"#,
    "\n",
    r#"note: the success response type of operation `listPets` and the success response type of operation `listPets` both name the identifier `ListPetsResponse`; the latter is emitted as `ListPetsResponse_2` (at paths["/owners"].get)"#,
    "\n",
    r#"note: the options type of operation `listPets` and the options type of operation `listPets` both name the identifier `ListPetsOptions`; the latter is emitted as `ListPetsOptions_2` (at paths["/owners"].get)"#,
    "\n",
    r#"note: the responses type of operation `listPets` and the responses type of operation `listPets` both name the identifier `ListPetsResponses`; the latter is emitted as `ListPetsResponses_2` (at paths["/owners"].get)"#,
    "\n",
);
const FLAGS_RENAMES: &str = concat!(
    r#"note: the status 200 response type of operation `listFlags` and the status 200 response type of operation `listFlags` both name the identifier `ListFlagsStatus200`; the latter is emitted as `ListFlagsStatus200_2` (at paths["/others"].get)"#,
    "\n",
    r#"note: the success response type of operation `listFlags` and the success response type of operation `listFlags` both name the identifier `ListFlagsResponse`; the latter is emitted as `ListFlagsResponse_2` (at paths["/others"].get)"#,
    "\n",
    r#"note: the options type of operation `listFlags` and the options type of operation `listFlags` both name the identifier `ListFlagsOptions`; the latter is emitted as `ListFlagsOptions_2` (at paths["/others"].get)"#,
    "\n",
    r#"note: the responses type of operation `listFlags` and the responses type of operation `listFlags` both name the identifier `ListFlagsResponses`; the latter is emitted as `ListFlagsResponses_2` (at paths["/others"].get)"#,
    "\n",
);

fn project(spec: &str, validate: &str) -> TempDir {
    let dir = tempdir().unwrap();
    std::fs::copy(fixture(spec), dir.path().join("spec.yaml")).unwrap();
    std::fs::write(
        dir.path().join("specmint.config.json"),
        format!(
            r#"{{"input":"spec.yaml","cache":{{"dir":".cache"}},"output":{{"path":"gen"}},"adapter":{{"validate":{validate}}},"plugins":{{"ts":true}}}}"#
        ),
    )
    .unwrap();
    dir
}

#[test]
fn generate_warns_about_each_spec_problem_and_still_writes_the_files() {
    let dir = project("broken.openapi.yaml", "true");

    let loud = run(dir.path(), &["generate", "--force"]);
    assert_eq!(loud.code, Some(0));
    assert_eq!(loud.stdout, "gen/types.ts\n");
    assert_eq!(
        loud.stderr,
        format!("warning: {DUPLICATE}\nwarning: {DANGLING}\n{PETS_RENAMES}")
    );

    let silent = run(dir.path(), &["generate", "--force", "-l", "silent"]);
    assert_eq!(
        (silent.code, silent.stdout.as_str(), silent.stderr.as_str()),
        (Some(0), "", "")
    );
}

#[test]
fn strict_validation_fails_generate_and_writes_nothing() {
    let dir = project("broken.openapi.yaml", r#""strict""#);

    let result = run(dir.path(), &["generate"]);

    assert_eq!(result.code, Some(1));
    assert_eq!(
        result.stderr,
        format!(
            "error: adapter: OpenAPI validation failed with 2 problem(s):\n  1. {DUPLICATE}\n  2. {DANGLING}\n"
        )
    );
    assert!(!dir.path().join("gen").exists());
}

#[test]
fn validate_exits_1_and_prints_each_spec_problem_as_an_error() {
    let dir = project("broken.openapi.yaml", "true");

    for (level, notes) in [("info", PETS_RENAMES), ("silent", "")] {
        let result = run(dir.path(), &["validate", "-l", level]);
        assert_eq!(result.code, Some(1));
        assert_eq!(result.stdout, "");
        assert_eq!(
            result.stderr,
            format!(
                "error: {DUPLICATE}\nerror: {DANGLING}\n{notes}specmint: spec.yaml has 2 problem(s)\n"
            )
        );
    }
}

#[test]
fn validate_exits_0_on_a_valid_spec_and_silent_prints_nothing() {
    let dir = tempdir().unwrap();
    let spec = fixture("tiny.openapi.yaml").display().to_string();

    let loud = run(dir.path(), &["validate", &spec]);
    assert_eq!(loud.code, Some(0));
    assert_eq!(loud.stdout, format!("specmint: {spec} is valid\n"));

    let silent = run(dir.path(), &["validate", &spec, "-l", "silent"]);
    assert_eq!(
        (silent.code, silent.stdout.as_str(), silent.stderr.as_str()),
        (Some(0), "", "")
    );
    assert!(
        !dir.path().join(".cache").exists(),
        "without a config, validate caches outside the current folder"
    );
}

const EXTENSION_NOTE: &str = r#"unresolved $ref `#/components/x-docs/Pets` in extension `x-docs` (no components/x-docs/Pets) (at paths["/pets"].get["x-docs"])"#;
const EXAMPLE_NOTE: &str = "$ref `#/components/schemas/Pet` inside example data is literal; OpenAPI doesn't follow it (at components.schemas.Pet.example)";

#[test]
fn generate_prints_each_note_and_strict_still_writes_the_files() {
    for validate in ["true", r#""strict""#] {
        let dir = project("notes.openapi.yaml", validate);

        let loud = run(dir.path(), &["generate", "--force"]);
        assert_eq!(loud.code, Some(0), "{validate}");
        assert_eq!(loud.stdout, "gen/types.ts\n");
        assert_eq!(
            loud.stderr,
            format!("note: {EXTENSION_NOTE}\nnote: {EXAMPLE_NOTE}\n")
        );

        let silent = run(dir.path(), &["generate", "--force", "-l", "silent"]);
        assert_eq!(
            (silent.code, silent.stdout.as_str(), silent.stderr.as_str()),
            (Some(0), "", "")
        );
    }
}

#[test]
fn validate_prints_notes_and_exits_0_when_a_spec_has_only_notes() {
    let dir = project("notes.openapi.yaml", "true");

    let loud = run(dir.path(), &["validate"]);
    assert_eq!(loud.code, Some(0));
    assert_eq!(loud.stdout, "specmint: spec.yaml is valid\n");
    assert_eq!(
        loud.stderr,
        format!("note: {EXTENSION_NOTE}\nnote: {EXAMPLE_NOTE}\n")
    );

    let silent = run(dir.path(), &["validate", "-l", "silent"]);
    assert_eq!(
        (silent.code, silent.stdout.as_str(), silent.stderr.as_str()),
        (Some(0), "", "")
    );
}

#[test]
fn generate_prints_problems_then_plugin_warnings_then_notes() {
    let dir = tempdir().unwrap();
    std::fs::copy(
        fixture("findings.openapi.yaml"),
        dir.path().join("spec.yaml"),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("specmint.config.json"),
        r#"{"input":"spec.yaml","cache":{"dir":".cache"},"output":{"path":"gen"},"plugins":{"ts":true,"zod":true}}"#,
    )
    .unwrap();

    let run = run(dir.path(), &["generate", "--force", "--plugins", "zod"]);
    assert_eq!(run.code, Some(0));
    let (before, renames) = run.stderr.split_at(run.stderr.find("note: the ").unwrap());
    assert_eq!(renames, PETS_RENAMES);
    assert_eq!(
        before,
        concat!(
            "warning: duplicate operationId `listPets` (at paths[\"/owners\"].get.operationId)\n",
            "warning: zod.ts imports its cycle types from types.ts, which the `ts` plugin writes, but `ts` is not in this run. Generate types.ts too or the import will not resolve\n",
            "note: $ref `#/components/schemas/Pet` inside example data is literal; OpenAPI doesn't follow it (at components.schemas.Pet.example)\n",
        )
    );
}

const FLAG_WARNING: &str = "warning: schema `Flag` has a boolean value, which a TypeScript `enum` member cannot hold, so types.ts writes it as an `as const` object\n";
const FLAG_NOTE: &str = "note: $ref `#/components/schemas/Flag` inside example data is literal; OpenAPI doesn't follow it (at components.schemas.Flag.example)\n";

fn flags_project(spec: &str, with_config: bool) -> TempDir {
    let dir = tempdir().unwrap();
    std::fs::copy(fixture(spec), dir.path().join("spec.yaml")).unwrap();
    if with_config {
        std::fs::write(
            dir.path().join("specmint.config.json"),
            r#"{"input":"spec.yaml","cache":{"dir":".cache"},"output":{"path":"gen"},"plugins":{"ts":{"enum":{"type":"enum"}}}}"#,
        )
        .unwrap();
    }
    dir
}

#[test]
fn validate_prints_plugin_warnings_between_problems_and_notes_without_changing_the_exit_code() {
    let valid = flags_project("flags.openapi.yaml", true);
    let loud = run(valid.path(), &["validate"]);
    assert_eq!(loud.code, Some(0));
    assert_eq!(loud.stdout, "specmint: spec.yaml is valid\n");
    assert_eq!(loud.stderr, format!("{FLAG_WARNING}{FLAG_NOTE}"));

    let silent = run(valid.path(), &["validate", "-l", "silent"]);
    assert_eq!(
        (silent.code, silent.stdout.as_str(), silent.stderr.as_str()),
        (Some(0), "", "")
    );

    let broken = flags_project("flags-broken.openapi.yaml", true);
    let loud = run(broken.path(), &["validate"]);
    assert_eq!(loud.code, Some(1));
    assert_eq!(
        loud.stderr,
        format!(
            "error: duplicate operationId `listFlags` (at paths[\"/others\"].get.operationId)\n{FLAG_WARNING}{FLAG_NOTE}{FLAGS_RENAMES}specmint: spec.yaml has 1 problem(s)\n"
        )
    );
}

#[test]
fn validate_without_a_config_has_no_plugin_warnings() {
    let dir = flags_project("flags.openapi.yaml", false);
    let result = run(dir.path(), &["validate", "spec.yaml"]);
    assert_eq!(result.code, Some(0));
    assert_eq!(result.stderr, FLAG_NOTE);
}

const COLLISION: &str = r#"schemas `Date` and `_Date` both name the identifier `_Date`; `_Date` is emitted as `_Date_2` (at components.schemas["_Date"])"#;

#[test]
fn validate_notes_schema_names_that_collide_with_or_without_a_config() {
    let dir = project("colliding-names.openapi.yaml", "true");

    let with_config = run(dir.path(), &["validate"]);
    assert_eq!(with_config.code, Some(0));
    assert_eq!(with_config.stderr, format!("note: {COLLISION}\n"));

    let without_config = run(dir.path(), &["validate", "spec.yaml"]);
    assert_eq!(without_config.code, Some(0));
    assert_eq!(without_config.stderr, with_config.stderr);

    let generated = run(dir.path(), &["generate", "--force"]);
    assert_eq!(generated.code, Some(0));
    assert_eq!(generated.stderr, format!("note: {COLLISION}\n"));
}
