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

fn schema_facts(yaml: &str) -> serde_json::Value {
    let spec = parse_openapi(yaml.as_bytes()).unwrap();
    serde_json::to_value(&spec.schemas).unwrap()
}

#[test]
fn the_parsed_spec_keeps_string_number_and_array_constraints() {
    let schemas = schema_facts(
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Slug: { type: string, minLength: 2, maxLength: 4, pattern: "^[a-z]+$" }
    Score: { type: number, minimum: 1.5, maximum: 9 }
    Count: { type: integer, minimum: 0, exclusiveMinimum: true, maximum: 10, exclusiveMaximum: true }
    Tags: { type: array, minItems: 1, maxItems: 3, items: { type: string } }
"#,
    );
    assert_eq!(schemas["Slug"]["constraints"]["length"]["min"], 2);
    assert_eq!(schemas["Slug"]["constraints"]["length"]["max"], 4);
    assert_eq!(schemas["Slug"]["constraints"]["pattern"], "^[a-z]+$");
    assert_eq!(schemas["Score"]["constraints"]["number"]["minimum"], 1.5);
    assert_eq!(schemas["Score"]["constraints"]["number"]["maximum"], 9.0);
    assert!(schemas["Count"]["constraints"]["number"]["minimum"].is_null());
    assert_eq!(
        schemas["Count"]["constraints"]["number"]["exclusive_minimum"],
        0.0
    );
    assert_eq!(
        schemas["Count"]["constraints"]["number"]["exclusive_maximum"],
        10.0
    );
    assert_eq!(schemas["Tags"]["length"]["min"], 1);
    assert_eq!(schemas["Tags"]["length"]["max"], 3);
}

#[test]
fn numeric_exclusive_bounds_in_the_openapi_3_1_form_parse_as_exclusive_bounds() {
    let schemas = schema_facts(
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Open: { type: number, exclusiveMinimum: 0, exclusiveMaximum: 1 }
    Looser: { type: integer, minimum: 5, exclusiveMinimum: 2 }
"#,
    );
    assert_eq!(
        schemas["Open"]["constraints"]["number"]["exclusive_minimum"],
        0.0
    );
    assert_eq!(
        schemas["Open"]["constraints"]["number"]["exclusive_maximum"],
        1.0
    );
    assert_eq!(schemas["Looser"]["constraints"]["number"]["minimum"], 5.0);
    assert!(schemas["Looser"]["constraints"]["number"]["exclusive_minimum"].is_null());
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
