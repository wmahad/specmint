use std::path::PathBuf;

use specmint::plugin::PluginRegistry;
use specmint::testing::config;
use specmint_plugins::builtin;

#[test]
fn every_plugin_rule_in_the_shared_table_gives_the_same_result_in_rust() {
    let table = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/specmint/test/plugin-rules.json");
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
