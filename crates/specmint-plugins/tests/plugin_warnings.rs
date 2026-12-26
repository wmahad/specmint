use tempfile::tempdir;

use specmint::generate::{ConfigSource, GenerateOptions, GenerateReport, generate};
use specmint::validate::{ValidateOptions, validate};

const SELF_ARRAY: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Forest:
      type: array
      items: { $ref: "#/components/schemas/Forest" }
    Leaf:
      type: object
      properties:
        id: { type: integer }
"##;

const NO_CYCLE: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Leaf:
      type: object
      properties:
        id: { type: integer }
"##;

fn run(spec: &str, plugins: serde_json::Value, filter: Option<&[&str]>) -> GenerateReport {
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("spec.yaml"), spec).unwrap();
    let config = serde_json::json!({
        "input": dir.path().join("spec.yaml"),
        "cache": { "dir": dir.path().join("cache") },
        "output": { "path": dir.path().join("out") },
        "plugins": plugins,
    });
    let config_path = dir.path().join("specmint.config.json");
    std::fs::write(&config_path, config.to_string()).unwrap();
    generate(GenerateOptions {
        config: ConfigSource::Path(config_path),
        input: None,
        plugins: specmint_plugins::builtin(),
        mode: None,
        plugin_filter: filter.map(|names| names.iter().map(|name| name.to_string()).collect()),
        force: true,
        write_schema: None,
        dry_run: false,
    })
    .unwrap()
}

#[test]
fn zod_alone_warns_when_the_ts_file_its_cycle_types_come_from_is_not_generated() {
    let report = run(
        SELF_ARRAY,
        serde_json::json!({ "ts": { "output": { "path": "models.ts" } }, "zod": true }),
        Some(&["zod"]),
    );
    assert_eq!(
        report.warnings,
        [
            "zod.ts imports its cycle types from models.ts, which the `ts` plugin writes, but `ts` is not in this run. Generate models.ts too or the import will not resolve"
        ]
    );
}

#[test]
fn no_warning_when_ts_runs_with_zod_or_is_off_or_zod_imports_nothing() {
    let on = serde_json::json!({ "ts": true, "zod": true });
    assert!(
        run(SELF_ARRAY, on.clone(), Some(&["ts", "zod"]))
            .warnings
            .is_empty()
    );
    assert!(run(SELF_ARRAY, on.clone(), None).warnings.is_empty());
    assert!(
        run(
            SELF_ARRAY,
            serde_json::json!({ "zod": true }),
            Some(&["zod"])
        )
        .warnings
        .is_empty()
    );
    assert!(run(NO_CYCLE, on, Some(&["zod"])).warnings.is_empty());
}

const BOOLEAN_ENUMS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /things:
    get:
      operationId: findThings
      parameters:
        - name: on
          in: query
          schema: { type: boolean, enum: [true, false] }
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Holder" }
components:
  schemas:
    Flag: { type: boolean, enum: [true] }
    Mixed: { enum: [a, 1, true] }
    Word: { type: string, enum: [a, b] }
    Holder:
      type: object
      properties:
        flag: { $ref: "#/components/schemas/Flag" }
        mixed: { $ref: "#/components/schemas/Mixed" }
"##;

fn enum_warnings(style: &str, filter: Option<&[&str]>) -> Vec<String> {
    run(
        BOOLEAN_ENUMS,
        serde_json::json!({ "ts": { "enum": { "type": style } }, "zod": true, "faker": true }),
        filter,
    )
    .warnings
}

#[test]
fn ts_names_each_enum_it_writes_as_an_as_const_object_because_a_typescript_enum_cannot_hold_a_boolean()
 {
    let because = "has a boolean value, which a TypeScript `enum` member cannot hold, so types.ts writes it as an `as const` object";
    assert_eq!(
        enum_warnings("enum", None),
        [
            format!("schema `Flag` {because}"),
            format!("schema `Mixed` {because}"),
            format!("inline enum on operation `findThings` parameter `on` {because}"),
        ]
    );
    assert_eq!(
        enum_warnings("constEnum", None),
        enum_warnings("enum", None)
    );
    assert!(enum_warnings("literal", None).is_empty());
    assert!(enum_warnings("inlineLiteral", None).is_empty());
    assert!(enum_warnings("asConst", None).is_empty());
    assert!(enum_warnings("enum", Some(&["zod"])).is_empty());
}

#[test]
fn validate_shows_the_plugin_warnings_generate_shows_and_still_passes() {
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("spec.yaml"), BOOLEAN_ENUMS).unwrap();
    let config = serde_json::json!({
        "input": dir.path().join("spec.yaml"),
        "cache": { "dir": dir.path().join("cache") },
        "output": { "path": dir.path().join("out") },
        "plugins": { "ts": { "enum": { "type": "enum" } } },
    });
    let config_path = dir.path().join("specmint.config.json");
    std::fs::write(&config_path, config.to_string()).unwrap();
    let generated = generate(GenerateOptions {
        config: ConfigSource::Path(config_path.clone()),
        input: None,
        plugins: specmint_plugins::builtin(),
        mode: None,
        plugin_filter: None,
        force: true,
        write_schema: None,
        dry_run: false,
    })
    .unwrap();

    let validated = validate(ValidateOptions {
        config: Some(ConfigSource::Path(config_path)),
        input: None,
        cache_dir_without_config: dir.path().join("unused"),
        plugins: specmint_plugins::builtin(),
    })
    .unwrap();

    assert_eq!(generated.warnings.len(), 3);
    assert_eq!(validated.warnings, generated.warnings);
    assert_eq!(validated.findings(), generated.findings());
    assert!(validated.is_valid());
}

#[test]
fn validate_without_a_config_has_no_plugin_warnings() {
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("spec.yaml"), BOOLEAN_ENUMS).unwrap();
    let validated = validate(ValidateOptions {
        config: None,
        input: Some(dir.path().join("spec.yaml").display().to_string()),
        cache_dir_without_config: dir.path().join("cache"),
        plugins: specmint_plugins::builtin(),
    })
    .unwrap();
    assert!(validated.warnings.is_empty());
}
