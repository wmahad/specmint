use std::path::{Path, PathBuf};

use tempfile::{TempDir, tempdir};

use specmint::adapter::{SpecNote, SpecProblem};
use specmint::generate::{ConfigSource, GenerateOptions, GenerateReport, generate};
use specmint::validate::{ValidateOptions, validate};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../specmint-core/tests/fixtures")
        .join(name)
}

fn project(spec: &str, adapter: serde_json::Value) -> (TempDir, PathBuf) {
    let dir = tempdir().unwrap();
    let config = serde_json::json!({
        "input": fixture(spec),
        "cache": { "dir": dir.path().join("cache") },
        "output": { "path": dir.path().join("gen") },
        "adapter": adapter,
        "plugins": { "ts": true }
    });
    let config_path = dir.path().join("specmint.config.json");
    std::fs::write(&config_path, config.to_string()).unwrap();
    (dir, config_path)
}

fn run(config_path: &Path) -> specmint::Result<GenerateReport> {
    generate(GenerateOptions {
        config: ConfigSource::Path(config_path.to_path_buf()),
        input: None,
        plugins: specmint_plugins::builtin(),
        mode: None,
        plugin_filter: None,
        force: true,
        write_schema: None,
        dry_run: false,
    })
}

fn broken_spec_problems() -> Vec<SpecProblem> {
    vec![
        SpecProblem {
            message: "duplicate operationId `listPets`".into(),
            location: r#"paths["/owners"].get.operationId"#.into(),
        },
        SpecProblem {
            message: "unresolved $ref `#/components/schemas/Owner` (no components/schemas/Owner)"
                .into(),
            location: r#"paths["/owners"].get.responses["200"].content["application/json"].schema"#
                .into(),
        },
    ]
}

#[test]
fn a_spec_with_problems_still_generates_and_reports_each_problem() {
    let (dir, config_path) = project("broken.openapi.yaml", serde_json::json!({}));

    let report = run(&config_path).unwrap();

    assert_eq!(report.problems, broken_spec_problems());
    assert!(dir.path().join("gen/types.ts").exists());
}

#[test]
fn strict_validation_fails_the_run_and_names_every_problem() {
    let (dir, config_path) = project(
        "broken.openapi.yaml",
        serde_json::json!({ "validate": "strict" }),
    );

    let err = run(&config_path).unwrap_err().to_string();

    assert_eq!(
        err,
        "adapter: OpenAPI validation failed with 2 problem(s):\n  \
         1. duplicate operationId `listPets` (at paths[\"/owners\"].get.operationId)\n  \
         2. unresolved $ref `#/components/schemas/Owner` (no components/schemas/Owner) \
         (at paths[\"/owners\"].get.responses[\"200\"].content[\"application/json\"].schema)"
    );
    assert!(!dir.path().join("gen/types.ts").exists());
}

#[test]
fn validation_off_reports_no_spec_problems() {
    let (_dir, config_path) = project(
        "broken.openapi.yaml",
        serde_json::json!({ "validate": false }),
    );

    assert_eq!(run(&config_path).unwrap().problems, []);
}

#[test]
fn strict_validation_generates_a_spec_without_problems() {
    let (_dir, config_path) = project(
        "tiny.openapi.yaml",
        serde_json::json!({ "validate": "strict" }),
    );

    assert_eq!(run(&config_path).unwrap().problems, []);
}

#[test]
fn an_unknown_validate_value_names_the_allowed_ones() {
    let (_dir, config_path) = project(
        "tiny.openapi.yaml",
        serde_json::json!({ "validate": "loud" }),
    );

    let err = run(&config_path).unwrap_err().to_string();

    assert!(
        err.contains(r#"expected true, false or "strict", got "loud""#),
        "{err}"
    );
}

#[test]
fn validate_reports_the_problems_of_an_input_without_a_config() {
    let cache = tempdir().unwrap();
    let report = validate(ValidateOptions {
        config: None,
        input: Some(fixture("broken.openapi.yaml").display().to_string()),
        cache_dir_without_config: cache.path().to_path_buf(),
        plugins: specmint_plugins::builtin(),
    })
    .unwrap();

    assert!(!report.is_valid());
    assert_eq!(report.problems, broken_spec_problems());
}

#[test]
fn validate_reads_the_configs_input_when_given_none() {
    let (_dir, config_path) = project("tiny.openapi.yaml", serde_json::json!({}));

    let report = validate(ValidateOptions {
        config: Some(ConfigSource::Path(config_path)),
        input: None,
        cache_dir_without_config: PathBuf::from("unused"),
        plugins: specmint_plugins::builtin(),
    })
    .unwrap();

    assert!(report.is_valid());
    assert_eq!(
        report.input,
        fixture("tiny.openapi.yaml").display().to_string()
    );
}

fn notes_spec_notes() -> Vec<SpecNote> {
    vec![
        SpecNote {
            message: "unresolved $ref `#/components/x-docs/Pets` in extension `x-docs` (no components/x-docs/Pets)".into(),
            location: r#"paths["/pets"].get["x-docs"]"#.into(),
        },
        SpecNote {
            message: "$ref `#/components/schemas/Pet` inside example data is literal; OpenAPI doesn't follow it".into(),
            location: "components.schemas.Pet.example".into(),
        },
    ]
}

#[test]
fn notes_are_reported_apart_from_spec_problems() {
    let (_dir, config_path) = project("notes.openapi.yaml", serde_json::json!({}));

    let report = run(&config_path).unwrap();

    assert_eq!(report.problems, []);
    assert_eq!(report.notes, notes_spec_notes());
}

#[test]
fn notes_do_not_fail_strict_validation() {
    let (dir, config_path) = project(
        "notes.openapi.yaml",
        serde_json::json!({ "validate": "strict" }),
    );

    let report = run(&config_path).unwrap();

    assert_eq!(report.notes, notes_spec_notes());
    assert!(dir.path().join("gen/types.ts").exists());
}

#[test]
fn validation_off_reports_no_notes() {
    let (_dir, config_path) = project(
        "notes.openapi.yaml",
        serde_json::json!({ "validate": false }),
    );

    assert_eq!(run(&config_path).unwrap().notes, []);
}

#[test]
fn a_spec_with_only_notes_is_valid() {
    let cache = tempdir().unwrap();
    let report = validate(ValidateOptions {
        config: None,
        input: Some(fixture("notes.openapi.yaml").display().to_string()),
        cache_dir_without_config: cache.path().to_path_buf(),
        plugins: specmint_plugins::builtin(),
    })
    .unwrap();

    assert!(report.is_valid());
    assert_eq!(report.notes, notes_spec_notes());
}

fn collision_note() -> SpecNote {
    SpecNote {
        message: "schemas `Date` and `_Date` both name the identifier `_Date`; `_Date` is emitted as `_Date_2`".into(),
        location: r#"components.schemas["_Date"]"#.into(),
    }
}

#[test]
fn validate_notes_schema_names_that_collide() {
    let (_dir, config_path) = project("colliding-names.openapi.yaml", serde_json::json!({}));
    let with_config = validate(ValidateOptions {
        config: Some(ConfigSource::Path(config_path.clone())),
        input: None,
        cache_dir_without_config: PathBuf::from("unused"),
        plugins: specmint_plugins::builtin(),
    })
    .unwrap();
    assert!(with_config.is_valid());
    assert_eq!(with_config.notes, vec![collision_note()]);

    let cache = tempdir().unwrap();
    let without_config = validate(ValidateOptions {
        config: None,
        input: Some(
            fixture("colliding-names.openapi.yaml")
                .display()
                .to_string(),
        ),
        cache_dir_without_config: cache.path().to_path_buf(),
        plugins: specmint_plugins::builtin(),
    })
    .unwrap();
    assert_eq!(without_config.notes, vec![collision_note()]);

    assert_eq!(run(&config_path).unwrap().notes, vec![collision_note()]);
}

#[test]
fn validate_reports_names_that_collide_only_in_a_plugins_configured_naming() {
    let dir = tempdir().unwrap();
    let spec = dir.path().join("spec.yaml");
    std::fs::write(
        &spec,
        r##"openapi: 3.0.3
info: { title: configured, version: "1" }
paths: {}
components:
  schemas:
    Pet: { type: object, properties: { id: { type: string } } }
    APet: { type: object, properties: { id: { type: string } } }
"##,
    )
    .unwrap();
    let config = serde_json::json!({
        "input": spec,
        "cache": { "dir": dir.path().join("cache") },
        "output": { "path": dir.path().join("gen") },
        "plugins": {
            "ts": true,
            "faker": {
                "overrides": [
                    { "match": { "kind": "schemaName", "pattern": "^Pet$" }, "naming": { "prefix": "createA" } }
                ]
            }
        }
    });
    let config_path = dir.path().join("specmint.config.json");
    std::fs::write(&config_path, config.to_string()).unwrap();

    let report = validate(ValidateOptions {
        config: Some(ConfigSource::Path(config_path.clone())),
        input: None,
        cache_dir_without_config: PathBuf::from("unused"),
        plugins: specmint_plugins::builtin(),
    })
    .unwrap();
    assert_eq!(
        report.notes,
        vec![SpecNote {
            message: "schemas `Pet` and `APet` both name the identifier `createAPet`; `APet` is emitted as `APet_2`".into(),
            location: r#"components.schemas["APet"]"#.into(),
        }]
    );
    assert_eq!(run(&config_path).unwrap().notes, report.notes);
}

fn validated(yaml: &str, plugins: Option<serde_json::Value>) -> specmint::Result<Vec<String>> {
    let dir = tempdir().unwrap();
    let spec = dir.path().join("spec.yaml");
    std::fs::write(&spec, yaml).unwrap();
    let config_path = dir.path().join("specmint.config.json");
    let with_config = plugins.is_some();
    if let Some(plugins) = plugins {
        let config = serde_json::json!({
            "input": spec,
            "cache": { "dir": dir.path().join("cache") },
            "output": { "path": dir.path().join("gen") },
            "plugins": plugins,
        });
        std::fs::write(&config_path, config.to_string()).unwrap();
    }
    let report = validate(ValidateOptions {
        config: with_config.then_some(ConfigSource::Path(config_path)),
        input: (!with_config).then(|| spec.display().to_string()),
        cache_dir_without_config: dir.path().join("cache"),
        plugins: specmint_plugins::builtin(),
    })?;
    Ok(report
        .problems
        .into_iter()
        .map(|problem| problem.message)
        .chain(report.notes.into_iter().map(|note| note.message))
        .collect())
}

const TWIN_OPERATIONS: &str = r##"openapi: 3.0.3
info: { title: twins, version: "1" }
paths:
  /a:
    get: { operationId: get_pet, responses: { "204": { description: none } } }
  /b:
    get: { operationId: getPet, responses: { "204": { description: none } } }
"##;

#[test]
fn validate_without_a_config_notes_operation_names_that_collide() {
    let problems = validated(TWIN_OPERATIONS, None).unwrap();
    assert!(
        problems.iter().any(|problem| problem.contains(
            "the msw handler of operation `get_pet` and the msw handler of operation `getPet`"
        )),
        "{problems:?}"
    );
}

#[test]
fn a_naming_that_gives_one_schema_two_equal_names_in_a_file_is_a_config_error() {
    let yaml = r##"openapi: 3.0.3
info: { title: clash, version: "1" }
paths: {}
components:
  schemas:
    Pet: { type: object, properties: { id: { type: string } } }
"##;
    let plugins = serde_json::json!({
        "ts": true,
        "faker": { "naming": { "prefix": "" } },
    });
    let error = validated(yaml, Some(plugins)).unwrap_err().to_string();
    assert!(
        error.contains("schema `Pet` two declarations named `Pet`"),
        "{error}"
    );
}

#[test]
fn a_rename_is_noted_whatever_validate_says() {
    for validate in [
        serde_json::json!(true),
        serde_json::json!(false),
        serde_json::json!("strict"),
    ] {
        let (_dir, config_path) = project(
            "colliding-names.openapi.yaml",
            serde_json::json!({ "validate": validate }),
        );
        let report = run(&config_path).unwrap();
        assert_eq!(report.notes, vec![collision_note()], "validate {validate}");
        assert!(report.problems.is_empty(), "validate {validate}");
    }
}

#[test]
fn renames_between_duplicate_operation_ids_are_noted_without_validation() {
    let dir = tempdir().unwrap();
    let spec = dir.path().join("spec.yaml");
    std::fs::write(
        &spec,
        r#"openapi: 3.0.3
info: { title: twice, version: "1" }
paths:
  /a: { get: { operationId: twice, responses: { "204": { description: ok } } } }
  /b: { get: { operationId: twice, responses: { "204": { description: ok } } } }
"#,
    )
    .unwrap();
    let config_path = dir.path().join("specmint.config.json");
    let config = serde_json::json!({
        "input": spec,
        "cache": { "dir": dir.path().join("cache") },
        "output": { "path": dir.path().join("gen") },
        "adapter": { "validate": false },
        "plugins": { "ts": true }
    });
    std::fs::write(&config_path, config.to_string()).unwrap();
    let report = run(&config_path).unwrap();
    assert!(
        report.notes.iter().any(|note| note.message.contains("_2")),
        "{:?}",
        report.notes
    );
}

#[test]
fn a_lifted_enum_that_takes_a_number_is_noted() {
    let dir = tempdir().unwrap();
    let spec = dir.path().join("spec.yaml");
    std::fs::write(
        &spec,
        r#"openapi: 3.0.3
info: { title: taken, version: "1" }
paths: {}
components:
  schemas:
    PetStatusEnum: { type: string, enum: [a, b] }
    Pet: { type: object, properties: { status: { type: string, enum: [c, d] } } }
"#,
    )
    .unwrap();
    let config_path = dir.path().join("specmint.config.json");
    let config = serde_json::json!({
        "input": spec,
        "cache": { "dir": dir.path().join("cache") },
        "output": { "path": dir.path().join("gen") },
        "adapter": { "enums": "root", "validate": false },
        "plugins": { "ts": true }
    });
    std::fs::write(&config_path, config.to_string()).unwrap();
    let report = run(&config_path).unwrap();
    assert_eq!(
        report.notes,
        vec![SpecNote {
            message: "`PetStatusEnum` is already a schema with other values, so this enum is named `PetStatusEnum2`".into(),
            location: "components.schemas.Pet".into(),
        }]
    );
}
