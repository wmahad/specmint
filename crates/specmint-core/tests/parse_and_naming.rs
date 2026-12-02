//! Parsing a spec and the naming rules shared by every plugin.

use specmint::adapter::parse_openapi;
use specmint::config::{EnumMemberNamingRule, NamingConfig};
use specmint::naming::{Naming, enum_member_name_with_rule};

#[test]
fn parses_fixture_schemas_and_operations() {
    let spec = parse_openapi(include_bytes!("fixtures/tiny.openapi.yaml")).unwrap();
    assert!(spec.schemas.contains_key("Pet"));
    assert!(spec.schemas.contains_key("AccountTypeEnum"));
    assert_eq!(spec.operations.len(), 3);
}

#[test]
fn enum_member_naming_matches_clean_script() {
    let rule = EnumMemberNamingRule::default();
    assert_eq!(
        enum_member_name_with_rule("Status", "no_additives", &rule),
        "NoAdditives"
    );
    assert_eq!(
        enum_member_name_with_rule("Status", "HTTP_OK", &rule),
        "HTTP_OK"
    );
    assert_eq!(enum_member_name_with_rule("Status", "OK", &rule), "OK");
    assert_eq!(
        enum_member_name_with_rule("HTTPHeader", "5_5_ETAG", &rule),
        "HTTPHeader55ETAG"
    );
}

#[test]
fn naming_config_applies_schema_prefix_and_rename_override() {
    let raw = r#"
[schema]
prefix = "I"
suffix = "Dto"
preserve_valid_identifier = false

[[overrides]]
match = { kind = "schema_name", pattern = "^Legacy" }
rename = "ModernName"
"#;
    let cfg = toml::from_str::<NamingConfig>(raw).unwrap().normalize();
    let naming = Naming::new(cfg).unwrap();
    assert_eq!(naming.schema_type_name("pet_status"), "IPetStatusDto");
    assert_eq!(naming.schema_type_name("LegacyFoo"), "ModernName");
}
