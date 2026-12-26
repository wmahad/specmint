use std::path::PathBuf;

fn checked_in_schema() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/specmint/src/generated/report.schema.json")
}

#[test]
fn the_checked_in_report_schema_matches_the_json_reporter() {
    let schema = format!(
        "{}\n",
        serde_json::to_string_pretty(&specmint::report::report_schema()).unwrap()
    );
    let path = checked_in_schema();
    if std::env::var_os("SPECMINT_UPDATE_SCHEMA").is_some() {
        std::fs::write(&path, &schema).unwrap();
    }
    let checked_in = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        checked_in == schema,
        "{} is out of date: run `SPECMINT_UPDATE_SCHEMA=1 cargo test -p specmint --test report_schema`",
        path.display()
    );
}
