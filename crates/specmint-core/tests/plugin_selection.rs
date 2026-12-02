//! Which built-in plugins a config, `--mode` and `--plugins` switch on, and
//! the errors for configs that can't run. All in memory.

mod common;

use common::config;
use serde_json::json;
use specmint::config::{Config, GenerateMode};
use specmint::plugin::PluginRegistry;
use specmint::plugins::builtin;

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
        "factories": { "enabled": true },
        "msw": { "enabled": true },
        "zod": { "enabled": true }
    } }))
}

fn error(cfg: serde_json::Value) -> String {
    select(&config(cfg), None, None).unwrap_err().to_string()
}

#[test]
fn only_the_types_plugin_is_on_by_default() {
    assert_eq!(select(&config(json!({})), None, None).unwrap(), ["types"]);
}

#[test]
fn builtin_plugins_run_in_dependency_order() {
    assert_eq!(
        select(&all_on(), None, None).unwrap(),
        ["types", "factories", "msw", "zod"]
    );
}

#[test]
fn types_mode_skips_factories_and_handlers_but_keeps_zod() {
    assert_eq!(
        select(&all_on(), Some(GenerateMode::Types), None).unwrap(),
        ["types", "zod"]
    );
}

#[test]
fn the_plugin_filter_picks_builtin_plugins_by_name() {
    assert_eq!(
        select(&config(json!({})), None, Some(&["zod", "types"])).unwrap(),
        ["types", "zod"]
    );
}

#[test]
fn each_plugin_reports_the_file_it_writes() {
    let cfg = config(json!({ "plugins": {
        "types": { "file": "api-types.ts" },
        "factories": { "enabled": true },
        "msw": { "enabled": true },
        "zod": { "enabled": true }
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
    let err = error(json!({ "plugins": { "mws": { "enabled": true } } }));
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
fn msw_with_the_faker_parser_and_factories_off_names_both_fixes() {
    assert_eq!(
        error(json!({ "plugins": { "msw": { "enabled": true } } })),
        "plugin[msw]: needs the `factories` plugin, which is off. \
         Switch on `factories`, or set plugins.msw.parser to \"data\"."
    );
}

#[test]
fn msw_with_the_data_parser_runs_without_factories() {
    let cfg = config(json!({ "plugins": { "msw": { "enabled": true, "parser": "data" } } }));
    assert_eq!(select(&cfg, None, None).unwrap(), ["types", "msw"]);
}

#[test]
fn factories_with_types_off_is_an_error() {
    assert_eq!(
        error(json!({ "plugins": {
            "types": { "enabled": false },
            "factories": { "enabled": true }
        } })),
        "plugin[factories]: needs the `types` plugin, which is off. Switch on `types`."
    );
}

#[test]
fn msw_with_types_off_is_an_error_even_with_the_data_parser() {
    assert_eq!(
        error(json!({ "plugins": {
            "types": { "enabled": false },
            "msw": { "enabled": true, "parser": "data" }
        } })),
        "plugin[msw]: needs the `types` plugin, which is off. Switch on `types`."
    );
}

#[test]
fn zod_runs_with_types_off() {
    let cfg = config(json!({ "plugins": {
        "types": { "enabled": false },
        "zod": { "enabled": true }
    } }));
    assert_eq!(select(&cfg, None, None).unwrap(), ["zod"]);
}

#[test]
fn the_plugin_filter_cannot_leave_out_a_dependency() {
    assert_eq!(
        select(&all_on(), None, Some(&["types", "msw"]))
            .unwrap_err()
            .to_string(),
        "plugin[msw]: needs the `factories` plugin, which is not in --plugins. \
         Add `factories` to --plugins, or set plugins.msw.parser to \"data\"."
    );
}

#[test]
fn an_unknown_msw_parser_lists_the_valid_ones() {
    let err = error(json!({ "plugins": {
        "factories": { "enabled": true },
        "msw": { "enabled": true, "parser": "fakr" }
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
                "match": { "kind": "schema_name", "pattern": "." },
                "enum_style": "literal"
            }] } }),
            "enum_style",
        ),
        (
            json!({ "adapter": { "discriminator": "propagate" } }),
            "discriminator",
        ),
        (json!({ "adapter": { "enum_suffix": " " } }), "enum_suffix"),
    ] {
        let mut raw = json!({ "source": { "input": "spec.yaml" }, "output": { "path": "out" } });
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
