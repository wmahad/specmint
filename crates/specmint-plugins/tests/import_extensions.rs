use std::collections::BTreeMap;

use serde_json::{Value, json};
use specmint::Config;
use specmint::testing::{TINY, files, spec};
use specmint_plugins::{FakerPlugin, MswPlugin, TsPlugin, ZodPlugin};

fn generated(output: Value) -> BTreeMap<String, String> {
    let mut output = output;
    output["path"] = json!("gen");
    let config = Config::from_json_str(
        &json!({
            "input": "tiny.openapi.yaml",
            "output": output,
            "plugins": {
                "ts": true,
                "faker": true,
                "msw": { "parser": "faker" },
                "zod": true
            }
        })
        .to_string(),
    )
    .unwrap();
    files(
        &[&TsPlugin, &FakerPlugin, &MswPlugin, &ZodPlugin],
        &spec(TINY),
        &config,
    )
}

fn import_paths(contents: &str) -> Vec<String> {
    let from = regex::Regex::new(r"(?m)^(?:import|export)\b[^;]*? from '([^']+)';").unwrap();
    from.captures_iter(contents)
        .map(|c| c[1].to_string())
        .collect()
}

fn relative_imports(files: &BTreeMap<String, String>, file: &str) -> Vec<String> {
    import_paths(&files[file])
        .into_iter()
        .filter(|path| path.starts_with('.'))
        .collect()
}

#[test]
fn relative_imports_have_no_extension_by_default() {
    let files = generated(json!({}));

    assert_eq!(relative_imports(&files, "factories.ts"), ["./types"]);
    assert_eq!(
        relative_imports(&files, "handlers.ts"),
        ["./types", "./factories"]
    );
}

#[test]
fn a_js_extension_ends_every_relative_import_of_the_faker_plugin_in_js() {
    let files = generated(json!({ "extension": { ".ts": ".js" } }));

    assert_eq!(relative_imports(&files, "factories.ts"), ["./types.js"]);
}

#[test]
fn a_js_extension_ends_every_relative_import_of_the_msw_plugin_in_js() {
    let files = generated(json!({ "extension": { ".ts": ".js" } }));

    assert_eq!(
        relative_imports(&files, "handlers.ts"),
        ["./types.js", "./factories.js"]
    );
}

#[test]
fn a_ts_extension_ends_every_relative_import_in_ts() {
    let files = generated(json!({ "extension": { ".ts": ".ts" } }));

    assert_eq!(relative_imports(&files, "factories.ts"), ["./types.ts"]);
    assert_eq!(
        relative_imports(&files, "handlers.ts"),
        ["./types.ts", "./factories.ts"]
    );
}

#[test]
fn an_empty_extension_writes_relative_imports_without_one() {
    let files = generated(json!({ "extension": { ".ts": "" } }));

    assert_eq!(relative_imports(&files, "factories.ts"), ["./types"]);
}

#[test]
fn package_imports_keep_their_names_with_a_js_extension() {
    let with_js = generated(json!({ "extension": { ".ts": ".js" } }));
    let without = generated(json!({}));

    for file in ["types.ts", "factories.ts", "handlers.ts", "zod.ts"] {
        let packages = |files: &BTreeMap<String, String>| -> Vec<String> {
            import_paths(&files[file])
                .into_iter()
                .filter(|path| !path.starts_with('.'))
                .collect()
        };
        assert_eq!(packages(&with_js), packages(&without), "{file}");
    }
    assert_eq!(import_paths(&with_js["zod.ts"]), ["zod"]);
    assert_eq!(
        import_paths(&with_js["handlers.ts"])[..2],
        ["msw".to_string(), "msw".to_string()]
    );
}

#[test]
fn the_ts_and_zod_plugins_write_no_relative_imports_with_a_js_extension() {
    let files = generated(json!({ "extension": { ".ts": ".js" } }));

    assert!(relative_imports(&files, "types.ts").is_empty());
    assert!(relative_imports(&files, "zod.ts").is_empty());
}

#[test]
fn an_extension_other_than_none_js_or_ts_is_a_config_error() {
    let config = Config::from_json_str(
        &json!({
            "input": "tiny.openapi.yaml",
            "output": { "path": "gen", "extension": { ".ts": ".mjs" } },
            "plugins": { "ts": true }
        })
        .to_string(),
    );

    assert!(config.is_err());
}
