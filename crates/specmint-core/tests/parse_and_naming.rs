use specmint::adapter::{SchemaNode, parse_openapi};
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
    let cfg: NamingConfig = serde_json::from_value(serde_json::json!({
        "schema": { "prefix": "I", "suffix": "Dto", "preserveValidIdentifier": false },
        "overrides": [{
            "match": { "kind": "schemaName", "pattern": "^Legacy" },
            "rename": "ModernName"
        }]
    }))
    .unwrap();
    let naming = Naming::new(cfg).unwrap();
    assert_eq!(naming.schema_type_name("pet_status"), "IPetStatusDto");
    assert_eq!(naming.schema_type_name("LegacyFoo"), "ModernName");
}

#[test]
fn a_const_schema_parses_as_a_const_enum_and_an_enum_schema_does_not() {
    let spec = parse_openapi(
        br#"
openapi: 3.0.3
info: { title: consts, version: "1" }
paths: {}
components:
  schemas:
    Status:
      type: string
      const: active
    Mode:
      type: string
      enum: [only]
"#,
    )
    .unwrap();
    let is_const = |name: &str| match &spec.schemas[name] {
        SchemaNode::Enum { is_const, .. } => *is_const,
        other => panic!("{name} parsed as {other:?}"),
    };
    assert!(is_const("Status"));
    assert!(!is_const("Mode"));
}

#[test]
fn enum_object_names_follow_kubb_camel_case() {
    let naming = Naming::new(NamingConfig::default()).unwrap();
    assert_eq!(naming.enum_object_name("PetStatus"), "petStatus");
    assert_eq!(naming.enum_object_name("ProxyHostALPN"), "proxyHostALPN");
    assert_eq!(naming.enum_object_name("HTTPHeader"), "HTTPHeader");
    assert_eq!(naming.enum_object_name("Default"), "_default");
    assert_eq!(naming.enum_object_name("Name"), "_name");
}

#[test]
fn status_code_names_follow_kubb_v5_pascal_case_with_lowercase_ranges() {
    let naming = Naming::new(NamingConfig::default()).unwrap();
    assert_eq!(naming.status_code_name("200"), "200");
    assert_eq!(naming.status_code_name("default"), "Default");
    assert_eq!(naming.status_code_name("4XX"), "4xx");
    assert_eq!(naming.status_code_name("2xx"), "2xx");
}
