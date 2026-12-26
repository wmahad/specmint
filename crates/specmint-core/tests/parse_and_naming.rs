use specmint::adapter::{MediaType, ParameterLocation, ParameterStyle, SchemaNode, parse_openapi};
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

#[test]
fn a_request_body_and_response_headers_parse_with_their_required_flags() {
    let spec = parse_openapi(
        br##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    post:
      operationId: needsBody
      requestBody:
        required: true
        content: { application/json: { schema: { type: string } } }
      responses:
        "200":
          description: ok
          headers:
            X-Rate-Limit: { schema: { type: integer } }
            X-Expires-After: { required: true, schema: { type: string } }
            Content-Type: { schema: { type: string } }
  /b:
    post:
      operationId: optionalBody
      requestBody:
        content: { application/json: { schema: { type: string } } }
      responses:
        "204": { description: none }
  /c:
    get:
      operationId: noBody
      responses:
        "204": { description: none }
"##,
    )
    .unwrap();
    let operation = |id: &str| {
        spec.operations
            .iter()
            .find(|op| op.operation_id == id)
            .unwrap()
    };

    assert!(operation("needsBody").request_body_required);
    assert!(!operation("optionalBody").request_body_required);
    assert!(!operation("noBody").request_body_required);

    let headers = &operation("needsBody").response_headers["200"];
    let mut summary: Vec<_> = headers
        .iter()
        .map(|h| (h.name.as_str(), h.required))
        .collect();
    summary.sort();
    assert_eq!(
        summary,
        [("X-Expires-After", true), ("X-Rate-Limit", false)]
    );
    assert!(
        headers
            .iter()
            .all(|h| h.location == ParameterLocation::Header)
    );
    assert!(operation("noBody").response_headers.is_empty());
}

#[test]
fn a_media_type_drops_its_parameters_and_reads_case_insensitively() {
    let media_type = MediaType::parse("Application/Vnd.Api+JSON; charset=utf-8");
    assert_eq!(media_type.essence(), "application/vnd.api+json");
    assert_eq!(media_type.subtype(), "vnd.api+json");
    assert!(media_type.is_json());
    assert!(MediaType::parse("text/json").is_json());
    assert!(!MediaType::parse("application/xml").is_json());
}

#[test]
fn content_type_names_come_from_the_naming_with_kubbs_three_well_known_types() {
    let naming = Naming::new(NamingConfig::default()).unwrap();
    let name = |content_type: &str| naming.content_type_name(&MediaType::parse(content_type));
    assert_eq!(name("application/json"), "Json");
    assert_eq!(name("Application/JSON; charset=utf-8"), "Json");
    assert_eq!(name("multipart/form-data"), "FormData");
    assert_eq!(name("application/x-www-form-urlencoded"), "FormUrlEncoded");
    assert_eq!(name("application/vnd.api+json"), "VndApiJson");
    assert_eq!(name("application/xml"), "Xml");
    assert_eq!(name("text/plain"), "Plain");
    assert_eq!(name("*/*"), "Unknown");
}

#[test]
fn schemas_that_sanitise_to_one_identifier_get_an_order_stable_suffix() {
    let naming = Naming::new(NamingConfig::default())
        .unwrap()
        .with_schemas(["Date", "Pet", "_Date", "Kind", "_Kind"]);

    assert_eq!(naming.schema_type_name("Date"), "_Date");
    assert_eq!(naming.schema_type_name("_Date"), "_Date_2");
    assert_eq!(naming.schema_type_name("Pet"), "Pet");
    assert_eq!(naming.schema_type_name("_Kind"), "_Kind_2");

    let messages: Vec<String> = naming.collisions().iter().map(|c| c.message()).collect();
    assert_eq!(messages.len(), 2);
    assert!(messages[0].contains("`Date` and `_Date`"), "{messages:?}");
    assert!(messages[1].contains("`Kind` and `_Kind`"), "{messages:?}");

    let reversed = Naming::new(NamingConfig::default())
        .unwrap()
        .with_schemas(["_Date", "Date"]);
    assert_eq!(reversed.schema_type_name("_Date"), "_Date");
    assert_eq!(reversed.schema_type_name("Date"), "_Date_2");
}

#[test]
fn a_suffixed_name_never_lands_on_another_schemas_name() {
    let naming = Naming::new(NamingConfig::default())
        .unwrap()
        .with_schemas(["Date", "_Date", "_Date_2"]);
    assert_eq!(naming.schema_type_name("_Date"), "_Date_3");
    assert_eq!(naming.schema_type_name("_Date_2"), "_Date_2");
}

#[test]
fn only_type_names_escape_lowercase_predefined_names() {
    let naming = Naming::new(
        serde_json::from_value(serde_json::json!({ "schema": { "case": "CamelCase" } })).unwrap(),
    )
    .unwrap();
    assert_eq!(naming.schema_type_name("string"), "_string");
    assert_eq!(naming.schema_value_name("string"), "string");
    assert_eq!(naming.schema_type_name("pet"), "pet");
}

#[test]
fn a_parameter_keeps_a_style_explode_and_allow_reserved_that_differ_from_its_defaults() {
    let spec = parse_openapi(
        br##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a/{id}/{plain}:
    get:
      operationId: styled
      parameters:
        - { name: id, in: path, required: true, style: matrix, explode: true, schema: { type: array, items: { type: string } } }
        - { name: plain, in: path, required: true, schema: { type: string } }
        - { name: tags, in: query, explode: false, schema: { type: array, items: { type: string } } }
        - { name: ids, in: query, style: pipeDelimited, schema: { type: array, items: { type: string } } }
        - { name: filter, in: query, style: deepObject, allowReserved: true, schema: { type: object } }
        - { name: q, in: query, schema: { type: string } }
        - { name: X-Ids, in: header, explode: true, schema: { type: array, items: { type: string } } }
      responses:
        "204": { description: none }
"##,
    )
    .unwrap();
    let facts: Vec<_> = spec.operations[0]
        .parameters
        .iter()
        .map(|p| (p.name.as_str(), p.style, p.explode, p.allow_reserved))
        .collect();
    assert_eq!(
        facts,
        [
            ("id", Some(ParameterStyle::Matrix), Some(true), false),
            ("plain", None, None, false),
            ("tags", None, Some(false), false),
            ("ids", Some(ParameterStyle::PipeDelimited), None, false),
            ("filter", Some(ParameterStyle::DeepObject), None, true),
            ("q", None, None, false),
            ("X-Ids", None, Some(true), false),
        ]
    );
}
