use std::collections::BTreeMap;

use serde_json::{Value, json};
use specmint::Config;
use specmint::testing::{TINY, files, spec};
use specmint_plugins::{FakerPlugin, MswPlugin, TsPlugin, ZodPlugin};

fn config(output: Value, zod: Value) -> specmint::Result<Config> {
    let mut output = output;
    output["path"] = json!("gen");
    Config::from_json_str(
        &json!({
            "input": "tiny.openapi.yaml",
            "output": output,
            "plugins": {
                "ts": true,
                "faker": true,
                "msw": { "parser": "faker" },
                "zod": zod
            }
        })
        .to_string(),
    )
}

fn generated_with_zod(output: Value, zod: Value) -> BTreeMap<String, String> {
    files(
        &[&TsPlugin, &FakerPlugin, &MswPlugin, &ZodPlugin],
        &spec(TINY),
        &config(output, zod).unwrap(),
    )
}

fn generated(output: Value) -> BTreeMap<String, String> {
    generated_with_zod(output, json!(true))
}

fn import_paths(contents: &str) -> Vec<String> {
    let from = regex::Regex::new(r"(?m)^import\b[^;]*? from '([^']+)';").unwrap();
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

fn js() -> Value {
    json!({ "extension": { ".ts": ".js" } })
}

fn ts() -> Value {
    json!({ "extension": { ".ts": ".ts" } })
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
    let files = generated(js());

    assert_eq!(relative_imports(&files, "factories.ts"), ["./types.js"]);
}

#[test]
fn a_js_extension_ends_every_relative_import_of_the_msw_plugin_in_js() {
    let files = generated(js());

    assert_eq!(
        relative_imports(&files, "handlers.ts"),
        ["./types.js", "./factories.js"]
    );
}

#[test]
fn a_js_extension_ends_a_relative_zod_import_path_in_js() {
    let files = generated_with_zod(js(), json!({ "importPath": "./lib/zod" }));

    assert_eq!(relative_imports(&files, "zod.ts"), ["./lib/zod.js"]);
}

#[test]
fn a_ts_extension_ends_every_relative_import_of_the_faker_plugin_in_ts() {
    let files = generated(ts());

    assert_eq!(relative_imports(&files, "factories.ts"), ["./types.ts"]);
}

#[test]
fn a_ts_extension_ends_every_relative_import_of_the_msw_plugin_in_ts() {
    let files = generated(ts());

    assert_eq!(
        relative_imports(&files, "handlers.ts"),
        ["./types.ts", "./factories.ts"]
    );
}

#[test]
fn a_ts_extension_replaces_the_extension_of_a_relative_zod_import_path() {
    let files = generated_with_zod(ts(), json!({ "importPath": "../shared/zod.js" }));

    assert_eq!(relative_imports(&files, "zod.ts"), ["../shared/zod.ts"]);
}

#[test]
fn a_relative_zod_import_path_to_an_mts_file_follows_the_extension() {
    for (output, import_path, written) in [
        (json!({}), "./lib/zod.mts", "./lib/zod.mts"),
        (ts(), "./lib/zod.mts", "./lib/zod.mts"),
        (js(), "./lib/zod.mts", "./lib/zod.mjs"),
        (ts(), "./lib/zod.mjs", "./lib/zod.mts"),
        (json!({}), "./lib/zod.mjs", "./lib/zod.mjs"),
    ] {
        let files = generated_with_zod(output, json!({ "importPath": import_path }));
        assert_eq!(relative_imports(&files, "zod.ts"), [written]);
    }
}

#[test]
fn an_empty_extension_writes_relative_imports_without_one() {
    let files = generated(json!({ "extension": { ".ts": "" } }));

    assert_eq!(relative_imports(&files, "factories.ts"), ["./types"]);
}

#[test]
fn package_imports_keep_their_names_with_a_js_extension() {
    let with_js = generated(js());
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
fn a_package_zod_import_path_keeps_its_name_with_a_js_extension() {
    let files = generated_with_zod(js(), json!({ "importPath": "@/lib/zod" }));

    assert_eq!(import_paths(&files["zod.ts"]), ["@/lib/zod"]);
}

#[test]
fn the_ts_plugin_writes_no_relative_imports_with_a_js_extension() {
    let files = generated(js());

    assert!(relative_imports(&files, "types.ts").is_empty());
}

#[test]
fn an_extension_other_than_none_js_or_ts_is_a_config_error() {
    let error = config(json!({ "extension": { ".ts": ".mjs" } }), json!(true))
        .unwrap_err()
        .to_string();

    assert!(
        error.contains(r#"expected "", ".js" or ".ts", got ".mjs""#),
        "{error}"
    );
}
