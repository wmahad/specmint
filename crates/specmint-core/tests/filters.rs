use serde_json::json;
use specmint::Config;
use specmint::adapter::{ParsedSpec, SchemaNode, SpecFilter, parse_openapi};
use specmint::config::Filter;

fn filtered(include: serde_json::Value, exclude: serde_json::Value) -> ParsedSpec {
    let include: Vec<Filter> = serde_json::from_value(include).unwrap();
    let exclude: Vec<Filter> = serde_json::from_value(exclude).unwrap();
    let spec = parse_openapi(include_bytes!("fixtures/filters.openapi.yaml")).unwrap();
    let spec = SpecFilter::new(&include, &exclude).unwrap().apply(spec);
    assert_refs_resolve(&spec);
    spec
}

fn operations(spec: &ParsedSpec) -> Vec<&str> {
    spec.operations
        .iter()
        .map(|op| op.operation_id.as_str())
        .collect()
}

fn schemas(spec: &ParsedSpec) -> Vec<&str> {
    spec.schemas.keys().map(String::as_str).collect()
}

fn assert_refs_resolve(spec: &ParsedSpec) {
    fn walk(node: &SchemaNode, spec: &ParsedSpec) {
        match node {
            SchemaNode::Ref { name } => assert!(
                spec.schemas.contains_key(name),
                "`{name}` is referenced but was filtered out"
            ),
            SchemaNode::Object {
                properties,
                additional_properties,
                ..
            } => {
                properties.values().for_each(|p| walk(p, spec));
                if let Some(additional) = additional_properties {
                    walk(additional, spec);
                }
            }
            SchemaNode::Array { items, .. } => walk(items, spec),
            SchemaNode::AllOf { items, .. }
            | SchemaNode::OneOf { items, .. }
            | SchemaNode::AnyOf { items, .. } => items.iter().for_each(|i| walk(i, spec)),
            _ => {}
        }
    }
    for schema in spec.schemas.values() {
        walk(schema, spec);
    }
    for op in &spec.operations {
        op.parameters.iter().for_each(|p| walk(&p.schema, spec));
        op.request_body.iter().for_each(|b| walk(b, spec));
        op.responses.values().for_each(|r| walk(r, spec));
        op.request_content
            .iter()
            .chain(op.response_content.values().flatten())
            .filter_map(|content| content.schema.as_ref())
            .for_each(|s| walk(s, spec));
        op.response_headers
            .values()
            .flatten()
            .for_each(|h| walk(&h.schema, spec));
    }
}

#[test]
fn no_filters_keep_the_whole_spec() {
    let spec = filtered(json!([]), json!([]));
    assert_eq!(operations(&spec).len(), 4);
    assert_eq!(schemas(&spec).len(), 7);
}

#[test]
fn an_include_by_tag_keeps_that_tags_operations_and_only_the_schemas_they_use() {
    let spec = filtered(json!([{ "type": "tag", "pattern": "pets" }]), json!([]));
    assert_eq!(operations(&spec), ["listPets", "createPet"]);
    assert_eq!(schemas(&spec), ["Category", "Pet", "Tag"]);
}

#[test]
fn an_exclude_by_tag_removes_those_operations_and_keeps_the_schemas() {
    let spec = filtered(json!([]), json!([{ "type": "tag", "pattern": "store" }]));
    assert_eq!(operations(&spec), ["listPets", "createPet"]);
    assert_eq!(schemas(&spec).len(), 7);
}

#[test]
fn an_operation_id_pattern_matches_anywhere_like_an_unanchored_regex() {
    let spec = filtered(
        json!([{ "type": "operationId", "pattern": "Pet" }]),
        json!([{ "type": "operationId", "pattern": "^list" }]),
    );
    assert_eq!(operations(&spec), ["createPet"]);
}

#[test]
fn a_path_filter_matches_the_full_url_path() {
    let spec = filtered(
        json!([{ "type": "path", "pattern": "^/store/" }]),
        json!([]),
    );
    assert_eq!(operations(&spec), ["getInventory", "placeOrder"]);
    assert_eq!(schemas(&spec), ["Inventory", "Order"]);
}

#[test]
fn a_method_filter_ignores_case() {
    let spec = filtered(json!([{ "type": "method", "pattern": "POST" }]), json!([]));
    assert_eq!(operations(&spec), ["createPet", "placeOrder"]);
}

#[test]
fn a_content_type_filter_matches_each_request_body_content_type() {
    let spec = filtered(
        json!([{ "type": "contentType", "pattern": "form-urlencoded" }]),
        json!([]),
    );
    assert_eq!(operations(&spec), ["createPet"]);
    assert_eq!(schemas(&spec), ["Category", "Pet", "Tag"]);
}

#[test]
fn an_include_by_schema_name_keeps_the_schemas_it_references_and_no_operations() {
    let spec = filtered(
        json!([{ "type": "schemaName", "pattern": "^Unused$" }]),
        json!([]),
    );
    assert!(operations(&spec).is_empty());
    assert_eq!(schemas(&spec), ["Unused", "UnusedChild"]);
}

#[test]
fn an_exclude_by_schema_name_drops_the_schemas_only_it_references() {
    let spec = filtered(
        json!([]),
        json!([{ "type": "schemaName", "pattern": "^Unused$" }]),
    );
    assert_eq!(operations(&spec).len(), 4);
    assert_eq!(
        schemas(&spec),
        ["Category", "Inventory", "Order", "Pet", "Tag"]
    );
}

#[test]
fn an_excluded_schema_that_a_kept_schema_references_is_kept() {
    let spec = filtered(
        json!([{ "type": "tag", "pattern": "pets" }]),
        json!([{ "type": "schemaName", "pattern": "^Category$" }]),
    );
    assert_eq!(schemas(&spec), ["Category", "Pet", "Tag"]);
}

#[test]
fn an_invalid_filter_pattern_fails_the_run_and_names_the_entry() {
    let err = Config::from_json_str(
        &json!({
            "input": "spec.yaml",
            "output": { "path": "out" },
            "exclude": [{ "type": "tag", "pattern": "ok" }, { "type": "path", "pattern": "(" }]
        })
        .to_string(),
    )
    .unwrap()
    .spec_filter()
    .unwrap_err()
    .to_string();
    assert!(err.contains("exclude[1].pattern: invalid regex"), "{err}");
}

#[test]
fn an_invalid_naming_override_pattern_names_the_entry_in_the_same_style() {
    let err = Config::from_json_str(
        &json!({
            "input": "spec.yaml",
            "output": { "path": "out" },
            "naming": { "overrides": [{ "match": { "kind": "schemaName", "pattern": "(" } }] }
        })
        .to_string(),
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("naming.overrides[0].match.pattern: invalid regex"),
        "{err}"
    );
}

#[test]
fn an_unknown_filter_type_fails_the_config() {
    let err = Config::from_json_str(
        &json!({
            "input": "spec.yaml",
            "output": { "path": "out" },
            "include": [{ "type": "summary", "pattern": "x" }]
        })
        .to_string(),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("summary"), "{err}");
}
