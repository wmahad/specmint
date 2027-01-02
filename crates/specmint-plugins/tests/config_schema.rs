use std::path::PathBuf;

fn checked_in_schema() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/specmint/src/generated/config.schema.json")
}

#[test]
fn the_checked_in_config_schema_matches_the_rust_config_types() {
    let schema = format!(
        "{}\n",
        serde_json::to_string_pretty(&specmint_plugins::config_schema()).unwrap()
    );
    let path = checked_in_schema();
    if std::env::var_os("SPECMINT_UPDATE_SCHEMA").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &schema).unwrap();
    }
    let checked_in = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        checked_in == schema,
        "{} is out of date: run `SPECMINT_UPDATE_SCHEMA=1 cargo test -p specmint-plugins --test config_schema`, then `pnpm --filter specmint generate:types`",
        path.display()
    );
}

fn contradictions(schema: &serde_json::Value, at: &str, found: &mut Vec<String>) {
    match schema {
        serde_json::Value::Object(map) => {
            if map.get("default") == Some(&serde_json::Value::Null) {
                found.push(at.to_string());
            }
            for (key, child) in map {
                contradictions(child, &format!("{at}/{key}"), found);
            }
        }
        serde_json::Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                contradictions(child, &format!("{at}/{index}"), found);
            }
        }
        _ => {}
    }
}

#[test]
fn an_option_without_a_fixed_default_states_none_since_null_is_not_a_value_it_takes() {
    let mut found = Vec::new();
    contradictions(&specmint_plugins::config_schema(), "", &mut found);
    assert_eq!(found, Vec::<String>::new());
}
