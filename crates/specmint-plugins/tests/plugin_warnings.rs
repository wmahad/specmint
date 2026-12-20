use tempfile::tempdir;

use specmint::generate::{ConfigSource, GenerateOptions, GenerateReport, generate};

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
