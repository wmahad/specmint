use std::collections::BTreeMap;
use std::path::PathBuf;

use tempfile::tempdir;

use specmint::generate::{ConfigSource, GenerateOptions, GenerateReport, generate};
use specmint::validate::{ValidateOptions, validate};

fn fixture() -> PathBuf {
    fixture_named("parity")
}

fn fixture_named(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../specmint-core/tests/fixtures/{name}.openapi.yaml"
    ))
}

fn generate_with(input: serde_json::Value) -> (GenerateReport, BTreeMap<String, String>) {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let out = dir.join("generated");
    let config = serde_json::json!({
        "input": input,
        "cache": { "dir": dir.join("cache") },
        "output": { "path": out, "defaultBanner": "full" },
        "plugins": { "ts": true, "faker": { "seed": 2 }, "msw": { "parser": "faker" }, "zod": true }
    });
    let report = generate(GenerateOptions {
        config: ConfigSource::Json {
            json: config.to_string(),
            path: dir.join("specmint.config.ts"),
        },
        input: None,
        plugins: specmint_plugins::builtin(),
        mode: None,
        plugin_filter: None,
        force: true,
        write_schema: None,
        dry_run: false,
    })
    .unwrap();
    let files = report
        .written
        .iter()
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(path).unwrap())
        })
        .collect();
    (report, files)
}

fn without_source_line(files: BTreeMap<String, String>) -> BTreeMap<String, String> {
    files
        .into_iter()
        .map(|(name, text)| {
            let kept: Vec<&str> = text
                .split_inclusive('\n')
                .filter(|line| !line.starts_with(" * Source: "))
                .collect();
            (name, kept.concat())
        })
        .collect()
}

#[test]
fn an_inline_yaml_or_json_string_or_an_object_generates_what_the_file_does() {
    let yaml = std::fs::read_to_string(fixture()).unwrap();
    let spec: serde_json::Value = serde_yaml::from_str(&yaml).unwrap();
    let json = serde_json::to_string_pretty(&spec).unwrap();
    let dir = tempdir().unwrap();
    let json_file = dir.path().join("parity.openapi.json");
    std::fs::write(&json_file, &json).unwrap();

    let (_, from_yaml_file) = generate_with(fixture().to_string_lossy().into());
    let (_, from_json_file) = generate_with(json_file.to_string_lossy().into());
    assert_eq!(from_yaml_file.len(), 4);
    let inputs = [
        ("inline YAML", serde_json::Value::String(yaml)),
        ("inline JSON", serde_json::Value::String(json)),
        ("object", spec),
    ];
    for (label, input) in inputs {
        let (report, files) = generate_with(input);
        assert!(!report.source_is_remote, "{label}");
        assert!(
            files
                .values()
                .all(|text| text.contains(" * Source: text content\n")),
            "{label}: an inline spec has no file name, so the banner says `text content` as kubb's does"
        );
        let files = without_source_line(files);
        assert_eq!(
            files,
            without_source_line(from_yaml_file.clone()),
            "{label}"
        );
        assert_eq!(
            files,
            without_source_line(from_json_file.clone()),
            "{label}"
        );
    }
}

fn assert_in_order(label: &str, text: &str, lines: &[&str]) {
    let mut from = 0;
    for line in lines {
        let at = text[from..]
            .find(line)
            .unwrap_or_else(|| panic!("{label}: `{line}` is missing or out of order in\n{text}"));
        from += at + line.len();
    }
}

#[test]
fn every_plugin_writes_the_specs_key_order_from_a_file_an_inline_string_or_an_object() {
    let path = fixture_named("key-order");
    let yaml = std::fs::read_to_string(&path).unwrap();
    let object: serde_json::Value = serde_yaml::from_str(&yaml).unwrap();
    let inputs = [
        (
            "file",
            serde_json::Value::String(path.to_string_lossy().into()),
        ),
        ("inline YAML", serde_json::Value::String(yaml)),
        ("object", object),
    ];
    for (label, input) in inputs {
        let (_, files) = generate_with(input);
        assert_in_order(
            label,
            &files["types.ts"],
            &[
                "export type Zoo = {\n  zone: string;\n  keeper?: string;\n  acres?: number;\n};",
                "export type Animal = {\n  yak?: string;\n  bear?: string;\n  moose?: string;\n};",
                "export type CreateZooOptions =",
                "body: CreateZooBodyXml;",
                "contentType: 'application/xml' | { request: 'application/xml' };",
                "body: CreateZooBodyJson;",
                "contentType?: 'application/json' | { request: 'application/json' };",
                "export type CreateZooResponses = {\n  '201':\n    | { contentType: 'text/plain'; data: CreateZooStatus201Plain }\n    | { contentType: 'application/json'; data: CreateZooStatus201Json };\n  '400': CreateZooStatus400;\n};",
                "export type ListAnimalsResponses = {\n  '200': ListAnimalsStatus200;\n  default: ListAnimalsStatusDefault;\n};",
            ],
        );
        assert_in_order(
            label,
            &files["factories.ts"],
            &[
                "export function createZoo(",
                "    zone: ",
                "    keeper: ",
                "    acres: ",
                "export function createAnimal(",
                "    yak: ",
                "    bear: ",
                "    moose: ",
            ],
        );
        assert_in_order(
            label,
            &files["handlers.ts"],
            &[
                "export function createZooHandler(",
                "      case 201: {",
                "      case 400: {",
                "export function listAnimalsHandler(",
            ],
        );
        assert_in_order(
            label,
            &files["zod.ts"],
            &[
                "export const zooSchema = z.object({\n  zone: z.string(),\n  keeper: z.string().optional(),\n  acres: z.int().optional()\n});",
                "export const animalSchema = z.object({\n  yak: z.string().optional(),\n  bear: z.string().optional(),\n  moose: z.string().optional()\n});",
            ],
        );
    }
}

#[test]
fn validate_reads_an_inline_spec_from_the_config() {
    let dir = tempdir().unwrap();
    let config = serde_json::json!({
        "input": std::fs::read_to_string(fixture()).unwrap(),
        "output": { "path": "gen" },
    });
    let report = validate(ValidateOptions {
        config: Some(ConfigSource::Json {
            json: config.to_string(),
            path: dir.path().join("specmint.config.ts"),
        }),
        input: None,
        cache_dir_without_config: dir.path().join("cache"),
        plugins: specmint_plugins::builtin(),
    })
    .unwrap();

    assert!(report.is_valid(), "{:?}", report.problems);
    assert_eq!(report.input, "the inline spec");
}
