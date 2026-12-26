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

#[test]
fn dry_run_lists_the_files_it_would_write_and_writes_nothing() {
    let dir = project("tiny.openapi.yaml", "true");

    let dry = run(dir.path(), &["generate", "--dry-run"]);

    assert_eq!(dry.code, Some(0));
    assert_eq!(dry.stdout, "created gen/types.ts\n");
    assert_eq!(
        dry.stderr,
        "specmint: dry run, 1 created, 0 changed, 0 removed, 0 unchanged; nothing was written\n"
    );
    assert!(!dir.path().join("gen").exists());
    assert!(!dir.path().join(".cache").exists());
}

#[test]
fn the_json_reporter_prints_one_report_on_stdout_and_an_error_report_on_failure() {
    let dir = project("broken.openapi.yaml", "true");

    let ok = run(dir.path(), &["generate", "--reporter", "json"]);
    assert_eq!(ok.code, Some(0));
    assert_eq!(ok.stderr, "");
    assert_eq!(ok.stdout.lines().count(), 1);
    let report: serde_json::Value = serde_json::from_str(&ok.stdout).unwrap();
    assert_eq!(report["status"], "ok");
    assert_eq!(report["configs"][0]["files"][0]["path"], "gen/types.ts");
    assert_eq!(report["configs"][0]["files"][0]["status"], "created");
    assert_eq!(
        report["configs"][0]["problems"].as_array().unwrap().len(),
        2
    );

    let dir = project("broken.openapi.yaml", r#""strict""#);
    let failed = run(dir.path(), &["generate", "--reporter", "json"]);
    assert_eq!(failed.code, Some(1));
    let report: serde_json::Value = serde_json::from_str(&failed.stdout).unwrap();
    assert_eq!(report["status"], "error");
    assert!(
        report["errors"][0]
            .as_str()
            .unwrap()
            .starts_with("adapter: OpenAPI validation failed with 2 problem(s)")
    );
}

#[test]
fn write_schema_and_dry_run_are_refused_together() {
    let dir = project("tiny.openapi.yaml", "true");
    let result = run(
        dir.path(),
        &["generate", "--dry-run", "--write-schema", "schema.yaml"],
    );
    assert_eq!(result.code, Some(2));
    assert!(
        result.stderr.contains("cannot be used with"),
        "{}",
        result.stderr
    );
}

#[cfg(unix)]
#[test]
fn output_passes_run_with_the_default_and_a_relative_config_path() {
    let dir = project("tiny.openapi.yaml", "true");
    let path = dir.path().join("specmint.config.json");
    let mut config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    config["output"]["postGenerate"] = serde_json::json!(["test -f gen/types.ts"]);
    std::fs::write(&path, config.to_string()).unwrap();
    let folder = dir.path().file_name().unwrap().to_string_lossy();
    let through_parent = format!("../{folder}/specmint.config.json");

    for flags in [
        &[][..],
        &["-c", "specmint.config.json"],
        &["-c", "./specmint.config.json"],
        &["-c", &through_parent],
    ] {
        let args: Vec<&str> = ["generate", "--force", "--reporter", "json"]
            .into_iter()
            .chain(flags.iter().copied())
            .collect();
        let result = run(dir.path(), &args);
        assert_eq!(result.code, Some(0), "{flags:?}: {}", result.stderr);
        let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
        assert_eq!(
            report["configs"][0]["files"][0]["path"], "gen/types.ts",
            "{flags:?}"
        );
    }

    let absolute = path.display().to_string();
    let result = run(
        dir.path(),
        &["generate", "--force", "--reporter", "json", "-c", &absolute],
    );
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(report["configs"][0]["files"][0]["path"], "gen/types.ts");
}

#[test]
fn the_json_reporter_and_dry_run_cover_every_config_of_an_array_in_one_report() {
    let dir = project("tiny.openapi.yaml", "true");
    let path = dir.path().join("specmint.config.json");
    let base: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let configs: Vec<serde_json::Value> = [("pets", "gen/pets"), ("store", "gen/store")]
        .into_iter()
        .map(|(name, output)| {
            let mut config = base.clone();
            config["name"] = name.into();
            config["output"]["path"] = output.into();
            config
        })
        .collect();
    std::fs::write(&path, serde_json::Value::Array(configs.clone()).to_string()).unwrap();

    let result = run(dir.path(), &["generate", "--dry-run", "--reporter", "json"]);

    assert_eq!(result.code, Some(0), "{}", result.stderr);
    assert_eq!(result.stdout.lines().count(), 1);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(report["dryRun"], true);
    for (index, name) in ["pets", "store"].into_iter().enumerate() {
        assert_eq!(report["configs"][index]["name"], name);
        assert_eq!(
            report["configs"][index]["files"][0]["path"],
            format!("gen/{name}/types.ts")
        );
    }
    assert!(!dir.path().join("gen").exists());

    let mut broken = configs;
    broken[0]["input"] = "missing.yaml".into();
    std::fs::write(&path, serde_json::Value::Array(broken).to_string()).unwrap();
    let result = run(dir.path(), &["generate", "--reporter", "json"]);

    assert_eq!(result.code, Some(1));
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(report["status"], "error");
    assert_eq!(report["errors"].as_array().unwrap().len(), 1);
    assert_eq!(report["errors"][0], report["configs"][0]["error"]);
    assert!(
        report["errors"][0].as_str().unwrap().starts_with("pets: "),
        "{report}"
    );
    assert_eq!(report["configs"][1]["error"], serde_json::Value::Null);
}
