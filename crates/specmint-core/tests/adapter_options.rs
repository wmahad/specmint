use serde_json::json;
use specmint::Config;
use specmint::adapter::{
    ParameterLocation, ParsedSpec, SchemaNode, SpecFindings, apply_adapter_options, parse_openapi,
};
use specmint::config::{AdapterConfig, DateType, IntegerType, UnknownType};

const SPEC: &str = r##"
openapi: 3.0.3
info: { title: options, version: "1" }
servers:
  - url: https://{region}.example.com/{version}
    variables:
      region: { default: eu, enum: [eu, us] }
      version: { default: v1 }
  - url: /relative
paths:
  /pets/{pet_id}/toys/{toy-id}:
    post:
      operationId: addToy
      parameters:
        - { name: pet_id, in: path, required: true, schema: { type: integer } }
        - { name: toy-id, in: path, required: true, schema: { type: string } }
        - { name: kind, in: query, schema: { type: string, enum: [ball, rope] } }
        - { name: only, in: query, schema: { type: string, enum: [one] } }
      requestBody:
        content:
          application/xml: { schema: { type: string } }
          application/json: { schema: { $ref: "#/components/schemas/Toy" } }
      responses:
        "200":
          description: ok
          content:
            text/plain: { schema: { type: string } }
            application/json: { schema: { $ref: "#/components/schemas/Toy" } }
        "204": { description: none }
        "400":
          description: bad
          content:
            text/plain: { schema: { type: string } }
  /uploads:
    put:
      operationId: upload
      requestBody:
        content:
          application/octet-stream: { schema: { type: string, format: binary } }
      responses: { "204": { description: none } }
components:
  schemas:
    Toy:
      type: object
      properties:
        color: { type: string, enum: [red, blue] }
        size: { type: string, enum: [s, m] }
        tags: { type: array, items: { type: string, enum: [new, old] } }
        owner:
          type: object
          properties:
            color: { type: string, enum: [red, blue] }
    Box:
      type: object
      properties:
        color: { type: string, enum: [red, blue] }
    ToyColorEnum: { type: string, enum: [green] }
    Shelf:
      type: object
      properties:
        toy: { type: object, properties: { color: { type: string, enum: [red, blue] } } }
    ShelfToyColorEnum: { type: string, enum: [red, blue], nullable: true }
"##;

fn adapter(options: serde_json::Value) -> Config {
    Config::for_plugins(json!({ "adapter": options })).unwrap()
}

fn adapted(options: serde_json::Value) -> (ParsedSpec, SpecFindings) {
    apply_adapter_options(parse_openapi(SPEC.as_bytes()).unwrap(), &adapter(options)).unwrap()
}

fn adapt_error(options: serde_json::Value) -> String {
    apply_adapter_options(parse_openapi(SPEC.as_bytes()).unwrap(), &adapter(options))
        .unwrap_err()
        .to_string()
}

fn property<'a>(schema: &'a SchemaNode, name: &str) -> &'a SchemaNode {
    match schema {
        SchemaNode::Object { properties, .. } => &properties[name],
        other => panic!("not an object: {other:?}"),
    }
}

fn reference(schema: &SchemaNode) -> &str {
    match schema {
        SchemaNode::Ref { name } => name,
        other => panic!("not a $ref: {other:?}"),
    }
}

#[test]
fn defaults_follow_kubb_except_integer_type() {
    let options = AdapterConfig::default();
    let mapping = options.type_mapping();
    assert_eq!(mapping.date, DateType::String);
    assert_eq!(mapping.integer, IntegerType::Number);
    assert_eq!(mapping.unknown, UnknownType::Unknown);
    assert_eq!(mapping.empty_schema, UnknownType::Unknown);
}

#[test]
fn empty_schema_type_follows_unknown_type_unless_set() {
    let mapping = adapter(json!({ "unknownType": "any" }))
        .adapter
        .type_mapping();
    assert_eq!(mapping.empty_schema, UnknownType::Any);
    let mapping = adapter(json!({ "unknownType": "any", "emptySchemaType": "unknown" }))
        .adapter
        .type_mapping();
    assert_eq!(mapping.unknown, UnknownType::Any);
    assert_eq!(mapping.empty_schema, UnknownType::Unknown);
}

#[test]
fn settings_take_only_their_documented_values() {
    for (key, value) in [
        ("dateType", "Date"),
        ("integerType", "int64"),
        ("unknownType", "void"),
        ("emptySchemaType", "never"),
        ("enums", "lifted"),
        ("pathParamsCasing", "snakecase"),
    ] {
        let raw =
            json!({ "input": "spec.yaml", "output": { "path": "gen" }, "adapter": { key: value } });
        let error = Config::from_json_str(&raw.to_string())
            .unwrap_err()
            .to_string();
        assert!(error.contains(value), "{key}: {error}");
    }
    let raw = json!({ "input": "spec.yaml", "output": { "path": "gen" }, "adapter": { "server": { "idx": 1 } } });
    assert!(Config::from_json_str(&raw.to_string()).is_err());
}

#[test]
fn without_settings_the_spec_is_unchanged() {
    let (spec, findings) = adapted(json!({}));
    let original = parse_openapi(SPEC.as_bytes()).unwrap();
    assert_eq!(spec.content_hash(), original.content_hash());
    assert!(findings.problems.is_empty() && findings.notes.is_empty());
}

#[test]
fn content_type_keeps_one_media_type_for_bodies_and_responses() {
    let (spec, findings) = adapted(json!({ "contentType": "application/json" }));
    let op = &spec.operations[0];
    assert_eq!(op.request_content.len(), 1);
    assert_eq!(op.request_content[0].content_type, "application/json");
    assert_eq!(reference(op.request_body.as_ref().unwrap()), "Toy");
    assert_eq!(reference(&op.responses["200"]), "Toy");
    assert_eq!(op.response_content["200"].len(), 1);
    assert!(matches!(op.responses["204"], SchemaNode::Unknown { .. }));
    assert!(matches!(op.responses["400"], SchemaNode::Unknown { .. }));
    assert!(!op.response_content.contains_key("400"));

    let notes: Vec<String> = findings.notes.iter().map(ToString::to_string).collect();
    assert!(
        notes
            .iter()
            .any(|n| n.contains("no `application/json` content")
                && n.contains(r#"paths["/pets/{pet_id}/toys/{toy-id}"].post.responses["400"]"#)),
        "{notes:?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.contains("request body")
                && n.contains(r#"paths["/uploads"].put.requestBody"#)),
        "{notes:?}"
    );
    assert!(spec.operations[1].request_body.is_none());
}

#[test]
fn content_type_picks_a_non_json_type_too() {
    let (spec, _) = adapted(json!({ "contentType": "text/plain; charset=utf-8" }));
    let op = &spec.operations[0];
    assert!(op.request_content.is_empty() && op.request_body.is_none());
    assert!(matches!(op.responses["200"], SchemaNode::Primitive { .. }));
}

#[test]
fn camel_case_renames_path_parameters_but_keeps_the_spec_path() {
    let (spec, findings) = adapted(json!({ "pathParamsCasing": "camelcase" }));
    let op = &spec.operations[0];
    let path: Vec<(&str, Option<&str>)> = op
        .parameters
        .iter()
        .filter(|p| p.location == ParameterLocation::Path)
        .map(|p| (p.name.as_str(), p.spec_name.as_deref()))
        .collect();
    assert_eq!(path, [("petId", Some("pet_id")), ("toyId", Some("toy-id"))]);
    assert_eq!(op.path, "/pets/{pet_id}/toys/{toy-id}");
    assert_eq!(op.code_path(), "/pets/{petId}/toys/{toyId}");
    let query: Vec<&str> = op
        .parameters
        .iter()
        .filter(|p| p.location == ParameterLocation::Query)
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(query, ["kind", "only"]);
    assert!(findings.problems.is_empty());
}

#[test]
fn camel_case_that_would_collide_keeps_the_name_and_is_a_problem() {
    let yaml = r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a/{pet_id}/{petId}:
    get:
      parameters:
        - { name: pet_id, in: path, required: true, schema: { type: string } }
        - { name: petId, in: path, required: true, schema: { type: string } }
      responses: { "204": { description: none } }
"#;
    let (spec, findings) = apply_adapter_options(
        parse_openapi(yaml.as_bytes()).unwrap(),
        &adapter(json!({ "pathParamsCasing": "camelcase" })),
    )
    .unwrap();
    assert_eq!(spec.operations[0].parameters[0].name, "pet_id");
    assert_eq!(spec.operations[0].code_path(), "/a/{pet_id}/{petId}");
    assert_eq!(findings.problems.len(), 1);
    assert!(
        findings.problems[0]
            .message
            .contains("`pet_id` would be renamed to `petId`")
    );
}

#[test]
fn root_enums_are_lifted_with_stable_reused_names() {
    let (spec, _) = adapted(json!({ "enums": "root" }));
    let toy = &spec.schemas["Toy"];
    assert_eq!(reference(property(toy, "color")), "ToyColorEnum2");
    assert_eq!(reference(property(toy, "size")), "ToySizeEnum");
    match property(toy, "tags") {
        SchemaNode::Array { items, .. } => assert_eq!(reference(items), "ToyTagsEnum"),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        reference(property(property(toy, "owner"), "color")),
        "ToyOwnerColorEnum"
    );
    assert_eq!(
        reference(property(&spec.schemas["Box"], "color")),
        "BoxColorEnum"
    );
    assert_eq!(
        reference(property(property(&spec.schemas["Shelf"], "toy"), "color")),
        "ShelfToyColorEnum2",
        "an existing schema with the same name and other values is never reused"
    );
    assert!(
        matches!(spec.schemas["ToyColorEnum"], SchemaNode::Enum { ref values, .. } if values.len() == 1)
    );
    assert!(
        matches!(spec.schemas["ToyColorEnum2"], SchemaNode::Enum { ref values, .. } if values.len() == 2)
    );

    let op = &spec.operations[0];
    assert_eq!(reference(&op.parameters[2].schema), "AddToyKindEnum");
    assert!(
        matches!(op.parameters[3].schema, SchemaNode::Enum { .. }),
        "a single-value enum is a constant and stays inline"
    );

    let (again, _) = adapted(json!({ "enums": "root" }));
    assert_eq!(
        again.schemas.keys().collect::<Vec<_>>(),
        spec.schemas.keys().collect::<Vec<_>>()
    );
}

#[test]
fn root_enums_reuse_a_name_for_the_same_values() {
    let yaml = r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    get:
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { type: object, properties: { mode: { type: string, enum: [x, y] } } }
            text/json:
              schema: { type: object, properties: { mode: { type: string, enum: [x, y] } } }
"#;
    let (spec, _) = apply_adapter_options(
        parse_openapi(yaml.as_bytes()).unwrap(),
        &adapter(json!({ "enums": "root" })),
    )
    .unwrap();
    assert_eq!(spec.schemas.keys().collect::<Vec<_>>(), ["GetA200ModeEnum"]);
}

#[test]
fn server_fills_variables_from_the_config_then_the_defaults() {
    let (spec, _) = adapted(json!({ "server": { "index": 0, "variables": { "region": "us" } } }));
    assert_eq!(spec.base_url.as_deref(), Some("https://us.example.com/v1"));
    let (spec, _) = adapted(json!({ "server": {} }));
    assert_eq!(spec.base_url.as_deref(), Some("https://eu.example.com/v1"));
    let (spec, _) = adapted(json!({ "server": { "index": 1 } }));
    assert_eq!(spec.base_url.as_deref(), Some("/relative"));
    let (spec, _) = adapted(json!({}));
    assert_eq!(spec.base_url, None);
}

#[test]
fn server_index_and_variables_are_checked() {
    let error = adapt_error(json!({ "server": { "index": 2 } }));
    assert!(
        error.contains("adapter.server.index: 2 is out of range, the spec declares 2"),
        "{error}"
    );
    let error = adapt_error(json!({ "server": { "variables": { "zone": "a" } } }));
    assert!(
        error.contains("adapter.server.variables.zone")
            && error.contains("declared: region, version"),
        "{error}"
    );
    let error = adapt_error(json!({ "server": { "variables": { "region": "ap" } } }));
    assert!(error.contains(r#""ap" is not one of eu, us"#), "{error}");
    let error = adapt_error(json!({ "server": { "index": 1, "variables": { "region": "eu" } } }));
    assert!(error.contains("declared: none"), "{error}");
}

#[test]
fn swagger_hosts_become_selectable_servers() {
    let swagger = r#"{"swagger":"2.0","info":{"title":"t","version":"1"},"host":"api.example.com","basePath":"/v2","schemes":["https"],"paths":{}}"#;
    let (spec, _) = apply_adapter_options(
        parse_openapi(swagger.as_bytes()).unwrap(),
        &adapter(json!({ "server": { "index": 0 } })),
    )
    .unwrap();
    assert_eq!(spec.base_url.as_deref(), Some("https://api.example.com/v2"));
}

fn parsed(yaml: &str, options: serde_json::Value) -> (ParsedSpec, SpecFindings) {
    apply_adapter_options(parse_openapi(yaml.as_bytes()).unwrap(), &adapter(options)).unwrap()
}

#[test]
fn a_media_range_covering_the_content_type_is_kept() {
    let spec = r#"
openapi: 3.0.3
info: { title: ranges, version: "1" }
paths:
  /a:
    get:
      operationId: getA
      responses:
        "200": { description: ok, content: { "*/*": { schema: { type: string } } } }
        "201": { description: ok, content: { "application/*": { schema: { type: string } } } }
        "202":
          description: ok
          content:
            "*/*": { schema: { type: string } }
            application/json: { schema: { type: boolean } }
        "203": { description: ok, content: { "text/*": { schema: { type: string } } } }
"#;
    let (spec, findings) = parsed(spec, json!({ "contentType": "application/json" }));
    let op = &spec.operations[0];
    let kept = |status: &str| -> Vec<&str> {
        op.response_content
            .get(status)
            .map_or(Vec::new(), |contents| {
                contents.iter().map(|c| c.content_type.as_str()).collect()
            })
    };
    assert_eq!(kept("200"), ["*/*"]);
    assert_eq!(kept("201"), ["application/*"]);
    assert_eq!(kept("202"), ["application/json"]);
    assert!(kept("203").is_empty());
    assert_eq!(findings.notes.len(), 1, "{:?}", findings.notes);
}

#[test]
fn a_default_port_is_left_out_of_the_chosen_server() {
    let spec = r#"
openapi: 3.0.3
info: { title: ports, version: "1" }
servers:
  - url: "{scheme}://api.test:{port}/v1"
    variables: { scheme: { default: https }, port: { default: "443" } }
  - url: http://api.test:80
  - url: http://[::1]:80/x
paths: {}
"#;
    let base = |server: serde_json::Value| parsed(spec, json!({ "server": server })).0.base_url;
    let url = |value: &str| Some(value.to_string());
    assert_eq!(base(json!({})), url("https://api.test/v1"));
    assert_eq!(
        base(json!({ "variables": { "scheme": "http" } })),
        url("http://api.test:443/v1")
    );
    assert_eq!(
        base(json!({ "variables": { "scheme": "http", "port": "80" } })),
        url("http://api.test/v1")
    );
    assert_eq!(base(json!({ "index": 1 })), url("http://api.test"));
    assert_eq!(base(json!({ "index": 2 })), url("http://[::1]/x"));
}

#[test]
fn a_path_parameter_that_would_be_renamed_to_nothing_says_so() {
    let spec = r#"
openapi: 3.0.3
info: { title: empty, version: "1" }
paths:
  /a/{_}:
    get:
      operationId: getA
      parameters: [{ name: _, in: path, required: true, schema: { type: string } }]
      responses: { "204": { description: ok } }
"#;
    let (spec, findings) = parsed(spec, json!({ "pathParamsCasing": "camelcase" }));
    assert_eq!(spec.operations[0].parameters[0].name, "_");
    let message = &findings.problems[0].message;
    assert!(message.contains("empty name"), "{message}");
    assert!(!message.contains("already uses"), "{message}");
}

#[test]
fn a_server_variable_the_spec_does_not_declare_is_a_problem() {
    let spec = r#"
openapi: 3.0.3
info: { title: unfilled, version: "1" }
servers: [{ url: "https://api.test/{base}" }]
paths: {}
"#;
    let (spec, findings) = parsed(spec, json!({ "server": {} }));
    assert_eq!(spec.base_url.as_deref(), Some("https://api.test/{base}"));
    let problem = &findings.problems[0];
    assert!(problem.message.contains("`{base}`"), "{}", problem.message);
    assert_eq!(problem.location, "servers[0].url");
}
