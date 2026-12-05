use std::path::PathBuf;

use specmint::plugin::PluginRegistry;
use specmint::testing::config;
use specmint_plugins::builtin;

#[test]
fn every_plugin_dependency_case_in_the_shared_table_gives_the_same_result_in_rust() {
    let table = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/specmint/test/plugin-dependencies.json");
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(table).unwrap()).unwrap();
    let registry = PluginRegistry::new(builtin()).unwrap();
    for case in cases {
        let cfg = config(serde_json::json!({ "plugins": case["plugins"] }));
        let error = registry
            .select(&cfg, None, None)
            .err()
            .map(|err| err.to_string());
        assert_eq!(
            error.as_deref(),
            case["error"].as_str(),
            "{}",
            case["plugins"]
        );
    }
}

#[test]
fn the_shared_table_has_a_case_for_every_plugin_dependency() {
    let table = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/specmint/test/plugin-dependencies.json");
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(table).unwrap()).unwrap();
    for plugin in builtin() {
        for dependency in plugin.dependencies() {
            let error = format!("plugin[{}]: needs the `{dependency}` plugin", plugin.name());
            assert!(
                cases.iter().any(|case| case["error"]
                    .as_str()
                    .is_some_and(|e| e.starts_with(&error))),
                "plugin-dependencies.json has no case for {error}"
            );
        }
    }
}
