use serde_json::json;
use specmint::config::{Config, GenerateMode};
use specmint::plugin::PluginRegistry;
use specmint::testing::config;
use specmint_plugins::builtin;

fn select(
    cfg: &Config,
    mode: Option<GenerateMode>,
    filter: Option<&[&str]>,
) -> specmint::Result<Vec<&'static str>> {
    let registry = PluginRegistry::new(builtin()).unwrap();
    let filter: Option<Vec<String>> = filter.map(|f| f.iter().map(|s| s.to_string()).collect());
    let selection = registry.select(cfg, mode, filter.as_deref())?;
    Ok(selection.names().collect())
}

fn all_on() -> Config {
    config(json!({ "plugins": {
        "ts": true,
        "faker": true,
        "msw": true,
        "zod": true
    } }))
}

fn error(cfg: serde_json::Value) -> String {
    select(&config(cfg), None, None).unwrap_err().to_string()
}

#[test]
fn no_plugin_is_on_unless_the_config_names_it() {
    assert!(select(&config(json!({})), None, None).unwrap().is_empty());
}

#[test]
fn true_or_options_switch_a_plugin_on_and_false_switches_it_off() {
    let cfg = config(json!({ "plugins": {
        "ts": true,
        "faker": false,
        "zod": { "inferred": false }
    } }));
    assert_eq!(select(&cfg, None, None).unwrap(), ["ts", "zod"]);
}

#[test]
fn builtin_plugins_run_in_dependency_order() {
    assert_eq!(
        select(&all_on(), None, None).unwrap(),
        ["ts", "faker", "msw", "zod"]
    );
}

#[test]
fn types_mode_skips_faker_and_msw_but_keeps_zod() {
    assert_eq!(
        select(&all_on(), Some(GenerateMode::Types), None).unwrap(),
        ["ts", "zod"]
    );
}

#[test]
fn the_plugin_filter_picks_builtin_plugins_by_name() {
    assert_eq!(
        select(&config(json!({})), None, Some(&["zod", "ts"])).unwrap(),
        ["ts", "zod"]
    );
}

#[test]
fn each_plugin_reports_the_file_it_writes() {
    let cfg = config(json!({ "plugins": {
        "ts": { "output": { "path": "api-types.ts" } },
        "faker": true,
        "msw": true,
        "zod": true
    } }));
    let registry = PluginRegistry::new(builtin()).unwrap();
    let files = registry
        .select(&cfg, None, None)
        .unwrap()
        .output_files(&cfg)
        .unwrap();
    assert_eq!(
        files,
        ["api-types.ts", "factories.ts", "handlers.ts", "zod.ts"].map(std::path::PathBuf::from)
    );
}

#[test]
fn a_config_section_for_an_unknown_builtin_plugin_is_an_error() {
    let err = error(json!({ "plugins": { "mws": true } }));
    assert!(err.contains("unknown plugin `mws`"), "{err}");
    assert!(err.contains("msw"), "{err}");
}

#[test]
fn an_unknown_option_in_a_plugin_section_names_the_plugin() {
    let err = error(json!({ "plugins": { "msw": { "base_ulr": "/api" } } }));
    assert!(err.contains("plugins.msw"), "{err}");
    assert!(err.contains("base_ulr"), "{err}");
}

#[test]
fn msw_with_the_faker_parser_and_faker_off_names_both_fixes() {
    assert_eq!(
        error(json!({ "plugins": { "ts": true, "msw": { "parser": "faker" } } })),
        "plugin[msw]: needs the `faker` plugin, which is off. \
         Switch on `faker`, or set plugins.msw.parser to \"data\"."
    );
}

#[test]
fn msw_without_a_parser_uses_data_and_runs_without_faker() {
    let cfg = config(json!({ "plugins": { "ts": true, "msw": true } }));
    assert_eq!(select(&cfg, None, None).unwrap(), ["ts", "msw"]);
}

#[test]
fn msw_with_the_data_parser_runs_without_faker() {
    let cfg = config(json!({ "plugins": { "ts": true, "msw": { "parser": "data" } } }));
    assert_eq!(select(&cfg, None, None).unwrap(), ["ts", "msw"]);
}

#[test]
fn faker_with_ts_off_is_an_error() {
    assert_eq!(
        error(json!({ "plugins": {
            "ts": false,
            "faker": true
        } })),
        "plugin[faker]: needs the `ts` plugin, which is off. Switch on `ts`."
    );
}

#[test]
fn msw_with_ts_off_is_an_error_even_with_the_data_parser() {
    assert_eq!(
        error(json!({ "plugins": {
            "ts": false,
            "msw": { "parser": "data" }
        } })),
        "plugin[msw]: needs the `ts` plugin, which is off. Switch on `ts`."
    );
}

#[test]
fn zod_runs_with_ts_off() {
    let cfg = config(json!({ "plugins": {
        "ts": false,
        "zod": true
    } }));
    assert_eq!(select(&cfg, None, None).unwrap(), ["zod"]);
}

#[test]
fn the_plugin_filter_cannot_leave_out_a_dependency() {
    assert_eq!(
        select(
            &config(json!({ "plugins": {
                "ts": true,
                "faker": true,
                "msw": { "parser": "faker" }
            } })),
            None,
            Some(&["ts", "msw"])
        )
        .unwrap_err()
        .to_string(),
        "plugin[msw]: needs the `faker` plugin, which is not in --plugins. \
         Add `faker` to --plugins, or set plugins.msw.parser to \"data\"."
    );
}

#[test]
fn an_unknown_msw_parser_lists_the_valid_ones() {
    let err = error(json!({ "plugins": {
        "faker": true,
        "msw": { "parser": "fakr" }
    } }));
    assert!(err.contains("plugins.msw.parser"), "{err}");
    assert!(err.contains("`fakr`"), "{err}");
    assert!(err.contains("`faker`") && err.contains("`data`"), "{err}");
}

#[test]
fn naming_keys_that_moved_into_plugins_are_rejected_in_core_config() {
    for (section, key) in [
        (
            json!({ "naming": { "factory": { "prefix": "make" } } }),
            "factory",
        ),
        (
            json!({ "naming": { "handler": { "suffix": "Msw" } } }),
            "handler",
        ),
        (json!({ "naming": { "zod": { "suffix": "Zod" } } }), "zod"),
        (
            json!({ "naming": { "factory_prefix": "make" } }),
            "factory_prefix",
        ),
        (
            json!({ "naming": { "handler_suffix": "Msw" } }),
            "handler_suffix",
        ),
        (
            json!({ "naming": { "overrides": [{
                "match": { "kind": "schemaName", "pattern": "." },
                "enum": { "type": "literal" }
            }] } }),
            "enum",
        ),
        (
            json!({ "naming": { "schema_case": "PascalCase" } }),
            "schema_case",
        ),
        (json!({ "adapter": { "enum_suffix": " " } }), "enum_suffix"),
    ] {
        let mut raw = json!({ "input": "spec.yaml", "output": { "path": "out" } });
        raw.as_object_mut()
            .unwrap()
            .extend(section.as_object().unwrap().clone());
        let err = Config::from_json_str(&raw.to_string())
            .unwrap_err()
            .to_string();
        assert!(
            err.contains(&format!("unknown field `{key}`")),
            "{section}: {err}"
        );
    }
}

#[test]
fn the_old_source_section_is_rejected() {
    let err = Config::from_json_str(
        &json!({ "source": { "input": "spec.yaml" }, "output": { "path": "out" } }).to_string(),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("unknown field `source`"), "{err}");
}

#[test]
fn a_plugin_value_that_is_not_a_switch_or_options_says_what_is_accepted() {
    assert_eq!(
        error(json!({ "plugins": { "ts": "yes" } })),
        "config: plugins.ts: expected true, false or an options object, got \"yes\""
    );
}

#[test]
fn a_client_validator_with_zod_off_names_both_fixes() {
    assert_eq!(
        error(json!({ "plugins": { "ts": true, "client": { "validator": "zod" } } })),
        "plugin[client]: needs the `zod` plugin, which is off. \
         Switch on `zod`, or set plugins.client.validator to false."
    );
}

#[test]
fn a_client_validator_runs_the_client_after_zod() {
    let cfg = config(json!({ "plugins": {
        "client": { "validator": { "response": "zod" } },
        "zod": true,
        "ts": true
    } }));
    assert_eq!(select(&cfg, None, None).unwrap(), ["ts", "zod", "client"]);
}

#[test]
fn a_client_without_a_validator_runs_without_zod() {
    let cfg = config(json!({ "plugins": { "ts": true, "client": { "validator": false } } }));
    assert_eq!(select(&cfg, None, None).unwrap(), ["ts", "client"]);
}
