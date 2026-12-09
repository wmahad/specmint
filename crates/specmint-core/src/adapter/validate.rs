use std::borrow::Borrow;
use std::collections::BTreeSet;
use std::fmt;

use openapiv3::{
    AdditionalProperties, OpenAPI, Operation, Parameter, ParameterSchemaOrContent, PathItem,
    ReferenceOr, RequestBody, Response, Schema, SchemaKind, Type,
};
use regex::Regex;
use tracing::warn;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecProblem {
    pub message: String,
    pub location: String,
}

impl SpecProblem {
    fn new(message: impl Into<String>, location: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            location: location.into(),
        }
    }
}

impl fmt::Display for SpecProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (at {})", self.message, self.location)
    }
}

pub fn validate_openapi(spec: &OpenAPI) -> Vec<SpecProblem> {
    let mut problems = Vec::new();

    if !spec.openapi.starts_with("3.0") {
        problems.push(SpecProblem::new(
            format!(
                "unsupported openapi version `{}` (expected 3.0.x)",
                spec.openapi
            ),
            "openapi",
        ));
    }

    let catalogs = ComponentCatalogs::from_spec(spec);
    check_duplicate_operation_ids(spec, &mut problems);
    check_path_parameters(spec, &mut problems);
    check_local_refs(spec, &catalogs, &mut problems);
    problems
}

pub fn problems_message(problems: &[SpecProblem]) -> String {
    let mut msg = format!(
        "OpenAPI validation failed with {} problem(s):",
        problems.len()
    );
    for (i, problem) in problems.iter().enumerate() {
        msg.push_str(&format!("\n  {}. {problem}", i + 1));
    }
    msg
}

fn key(base: &str, name: &str) -> String {
    let plain = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if plain {
        format!("{base}.{name}")
    } else {
        format!("{base}[{name:?}]")
    }
}

fn index(base: &str, i: usize) -> String {
    format!("{base}[{i}]")
}

fn operation_location(path: &str, method: &str) -> String {
    key(&key("paths", path), method)
}

struct ComponentCatalogs {
    schemas: BTreeSet<String>,
    responses: BTreeSet<String>,
    parameters: BTreeSet<String>,
    request_bodies: BTreeSet<String>,
}

impl ComponentCatalogs {
    fn from_spec(spec: &OpenAPI) -> Self {
        let mut out = Self {
            schemas: BTreeSet::new(),
            responses: BTreeSet::new(),
            parameters: BTreeSet::new(),
            request_bodies: BTreeSet::new(),
        };
        if let Some(c) = &spec.components {
            out.schemas.extend(c.schemas.keys().cloned());
            out.responses.extend(c.responses.keys().cloned());
            out.parameters.extend(c.parameters.keys().cloned());
            out.request_bodies.extend(c.request_bodies.keys().cloned());
        }
        out
    }

    fn contains(&self, kind: &str, name: &str) -> bool {
        match kind {
            "schemas" => self.schemas.contains(name),
            "responses" => self.responses.contains(name),
            "parameters" => self.parameters.contains(name),
            "requestBodies" => self.request_bodies.contains(name),
            _ => true,
        }
    }
}

fn check_duplicate_operation_ids(spec: &OpenAPI, problems: &mut Vec<SpecProblem>) {
    let mut seen = BTreeSet::new();
    for (path, method, op) in spec.operations() {
        let Some(id) = op.operation_id.as_deref() else {
            continue;
        };
        if !seen.insert(id.to_string()) {
            problems.push(SpecProblem::new(
                format!("duplicate operationId `{id}`"),
                key(&operation_location(path, method), "operationId"),
            ));
        }
    }
}

fn check_path_parameters(spec: &OpenAPI, problems: &mut Vec<SpecProblem>) {
    let brace_re = Regex::new(r"\{([^}/]+)\}").expect("static regex");
    for (path, item_ref) in spec.paths.iter() {
        let Some(item) = item_ref.as_item() else {
            continue;
        };
        let template_params: BTreeSet<String> = brace_re
            .captures_iter(path)
            .filter_map(|c| c.get(1).map(|m| m.as_str().to_string()))
            .collect();
        if template_params.is_empty() {
            continue;
        }

        for (method, op) in item.iter() {
            let declared = declared_path_param_names(spec, item, op);
            for name in &template_params {
                if !declared.contains(name) {
                    problems.push(SpecProblem::new(
                        format!("path template `{{{name}}}` has no matching path parameter"),
                        operation_location(path, method),
                    ));
                }
            }
        }
    }
}

fn declared_path_param_names(spec: &OpenAPI, item: &PathItem, op: &Operation) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for p in item.parameters.iter().chain(op.parameters.iter()) {
        if let Some(name) = path_param_name(spec, p) {
            names.insert(name);
        }
    }
    names
}

fn path_param_name(spec: &OpenAPI, param: &ReferenceOr<Parameter>) -> Option<String> {
    let resolved = match param {
        ReferenceOr::Item(p) => Some(p),
        ReferenceOr::Reference { reference } => {
            let name = reference.strip_prefix("#/components/parameters/")?;
            match spec.components.as_ref()?.parameters.get(name)? {
                ReferenceOr::Item(p) => Some(p),
                ReferenceOr::Reference { reference: inner } => {
                    let name = inner.strip_prefix("#/components/parameters/")?;
                    match spec.components.as_ref()?.parameters.get(name)? {
                        ReferenceOr::Item(p) => Some(p),
                        ReferenceOr::Reference { .. } => None,
                    }
                }
            }
        }
    };
    match resolved? {
        Parameter::Path { parameter_data, .. } => Some(parameter_data.name.clone()),
        _ => None,
    }
}

struct RefUse {
    reference: String,
    location: String,
}

fn check_local_refs(spec: &OpenAPI, catalogs: &ComponentCatalogs, problems: &mut Vec<SpecProblem>) {
    let mut refs = Vec::new();

    if let Some(c) = &spec.components {
        for (name, schema) in &c.schemas {
            collect_schema_refs(schema, key("components.schemas", name), &mut refs);
        }
        for (name, resp) in &c.responses {
            collect_response_refs(resp, key("components.responses", name), &mut refs);
        }
        for (name, param) in &c.parameters {
            collect_parameter_refs(param, key("components.parameters", name), &mut refs);
        }
        for (name, body) in &c.request_bodies {
            collect_request_body_refs(body, key("components.requestBodies", name), &mut refs);
        }
    }

    for (path, item_ref) in spec.paths.iter() {
        let Some(item) = item_ref.as_item() else {
            continue;
        };
        let item_loc = key("paths", path);
        for (i, param) in item.parameters.iter().enumerate() {
            collect_parameter_refs(param, index(&key(&item_loc, "parameters"), i), &mut refs);
        }
        for (method, op) in item.iter() {
            let op_loc = key(&item_loc, method);
            for (i, param) in op.parameters.iter().enumerate() {
                collect_parameter_refs(param, index(&key(&op_loc, "parameters"), i), &mut refs);
            }
            if let Some(body) = &op.request_body {
                collect_request_body_refs(body, key(&op_loc, "requestBody"), &mut refs);
            }
            let responses_loc = key(&op_loc, "responses");
            for (status, resp) in &op.responses.responses {
                collect_response_refs(resp, key(&responses_loc, &status.to_string()), &mut refs);
            }
            if let Some(resp) = &op.responses.default {
                collect_response_refs(resp, key(&responses_loc, "default"), &mut refs);
            }
        }
    }

    let mut skipped = BTreeSet::new();
    for RefUse {
        reference: r,
        location,
    } in refs
    {
        if let Some((kind, name)) = parse_components_ref(&r) {
            if !catalogs.contains(kind, name) {
                problems.push(SpecProblem::new(
                    format!("unresolved $ref `{r}` (no components/{kind}/{name})"),
                    location,
                ));
            }
        } else if r.starts_with("#/") && skipped.insert(r.clone()) {
            warn!(reference = %r, "skipping non-components local $ref during validation");
        }
    }
}

fn parse_components_ref(r: &str) -> Option<(&str, &str)> {
    let rest = r.strip_prefix("#/components/")?;
    let (kind, name) = rest.split_once('/')?;
    if name.is_empty() || name.contains('/') {
        return None;
    }
    Some((kind, name))
}

fn collect_schema_refs<S: Borrow<Schema>>(
    schema: &ReferenceOr<S>,
    loc: String,
    out: &mut Vec<RefUse>,
) {
    match schema {
        ReferenceOr::Reference { reference } => out.push(RefUse {
            reference: reference.clone(),
            location: loc,
        }),
        ReferenceOr::Item(schema) => collect_schema_body_refs(schema.borrow(), &loc, out),
    }
}

fn collect_schema_body_refs(schema: &Schema, loc: &str, out: &mut Vec<RefUse>) {
    match &schema.schema_kind {
        SchemaKind::Type(Type::Object(obj)) => {
            let props = key(loc, "properties");
            for (name, prop) in &obj.properties {
                collect_schema_refs(prop, key(&props, name), out);
            }
            if let Some(AdditionalProperties::Schema(s)) = &obj.additional_properties {
                collect_schema_refs(s, key(loc, "additionalProperties"), out);
            }
        }
        SchemaKind::Type(Type::Array(arr)) => {
            if let Some(items) = &arr.items {
                collect_schema_refs(items, key(loc, "items"), out);
            }
        }
        SchemaKind::OneOf { one_of } => collect_list_refs(one_of, &key(loc, "oneOf"), out),
        SchemaKind::AllOf { all_of } => collect_list_refs(all_of, &key(loc, "allOf"), out),
        SchemaKind::AnyOf { any_of } => collect_list_refs(any_of, &key(loc, "anyOf"), out),
        SchemaKind::Not { not } => collect_schema_refs(not, key(loc, "not"), out),
        SchemaKind::Any(any) => {
            let props = key(loc, "properties");
            for (name, prop) in &any.properties {
                collect_schema_refs(prop, key(&props, name), out);
            }
            collect_list_refs(&any.one_of, &key(loc, "oneOf"), out);
            collect_list_refs(&any.all_of, &key(loc, "allOf"), out);
            collect_list_refs(&any.any_of, &key(loc, "anyOf"), out);
            if let Some(items) = &any.items {
                collect_schema_refs(items, key(loc, "items"), out);
            }
            if let Some(AdditionalProperties::Schema(s)) = &any.additional_properties {
                collect_schema_refs(s, key(loc, "additionalProperties"), out);
            }
            if let Some(not) = &any.not {
                collect_schema_refs(not, key(loc, "not"), out);
            }
        }
        SchemaKind::Type(_) => {}
    }
}

fn collect_list_refs(schemas: &[ReferenceOr<Schema>], loc: &str, out: &mut Vec<RefUse>) {
    for (i, s) in schemas.iter().enumerate() {
        collect_schema_refs(s, index(loc, i), out);
    }
}

fn collect_content_refs(content: &openapiv3::Content, loc: &str, out: &mut Vec<RefUse>) {
    let content_loc = key(loc, "content");
    for (media_type, media) in content {
        if let Some(schema) = &media.schema {
            collect_schema_refs(schema, key(&key(&content_loc, media_type), "schema"), out);
        }
    }
}

fn collect_parameter_refs(param: &ReferenceOr<Parameter>, loc: String, out: &mut Vec<RefUse>) {
    match param {
        ReferenceOr::Reference { reference } => out.push(RefUse {
            reference: reference.clone(),
            location: loc,
        }),
        ReferenceOr::Item(p) => {
            let data = match p {
                Parameter::Query { parameter_data, .. }
                | Parameter::Header { parameter_data, .. }
                | Parameter::Path { parameter_data, .. }
                | Parameter::Cookie { parameter_data, .. } => parameter_data,
            };
            match &data.format {
                ParameterSchemaOrContent::Schema(s) => {
                    collect_schema_refs(s, key(&loc, "schema"), out)
                }
                ParameterSchemaOrContent::Content(content) => {
                    collect_content_refs(content, &loc, out)
                }
            }
        }
    }
}

fn collect_request_body_refs(body: &ReferenceOr<RequestBody>, loc: String, out: &mut Vec<RefUse>) {
    match body {
        ReferenceOr::Reference { reference } => out.push(RefUse {
            reference: reference.clone(),
            location: loc,
        }),
        ReferenceOr::Item(body) => collect_content_refs(&body.content, &loc, out),
    }
}

fn collect_response_refs(resp: &ReferenceOr<Response>, loc: String, out: &mut Vec<RefUse>) {
    match resp {
        ReferenceOr::Reference { reference } => out.push(RefUse {
            reference: reference.clone(),
            location: loc,
        }),
        ReferenceOr::Item(resp) => collect_content_refs(&resp.content, &loc, out),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openapiv3::OpenAPI;

    fn parse(yaml: &str) -> OpenAPI {
        let mut doc: serde_json::Value =
            serde_json::to_value(serde_yaml::from_str::<serde_yaml::Value>(yaml).unwrap()).unwrap();
        crate::adapter::parse::rewrite_const_to_enum(&mut doc);
        serde_json::from_value(doc).unwrap()
    }

    #[test]
    fn a_duplicate_operation_id_is_reported_at_the_second_operation() {
        let spec = parse(
            r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    get:
      operationId: same
      responses: { "200": { description: ok } }
  /b:
    get:
      operationId: same
      responses: { "200": { description: ok } }
"#,
        );
        assert_eq!(
            validate_openapi(&spec),
            [SpecProblem::new(
                "duplicate operationId `same`",
                r#"paths["/b"].get.operationId"#,
            )]
        );
    }

    #[test]
    fn a_path_template_without_a_path_parameter_is_reported_at_the_operation() {
        let spec = parse(
            r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets/{petId}:
    get:
      operationId: getPet
      responses: { "200": { description: ok } }
"#,
        );
        assert_eq!(
            validate_openapi(&spec),
            [SpecProblem::new(
                "path template `{petId}` has no matching path parameter",
                r#"paths["/pets/{petId}"].get"#,
            )]
        );
    }

    #[test]
    fn an_unresolved_schema_ref_is_reported_where_it_is_used() {
        let spec = parse(
            r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets:
    get:
      operationId: list
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema:
                $ref: '#/components/schemas/Missing'
components:
  schemas:
    Owner:
      type: object
      properties:
        pet:
          $ref: '#/components/schemas/Missing'
"#,
        );
        assert_eq!(
            validate_openapi(&spec),
            [
                SpecProblem::new(
                    "unresolved $ref `#/components/schemas/Missing` (no components/schemas/Missing)",
                    "components.schemas.Owner.properties.pet",
                ),
                SpecProblem::new(
                    "unresolved $ref `#/components/schemas/Missing` (no components/schemas/Missing)",
                    r#"paths["/pets"].get.responses["200"].content["application/json"].schema"#,
                ),
            ]
        );
    }

    #[test]
    fn the_tiny_fixture_has_no_problems() {
        let bytes = std::fs::read("tests/fixtures/tiny.openapi.yaml").unwrap();
        let spec = crate::adapter::parse::load_openapi(&bytes).unwrap();
        assert_eq!(validate_openapi(&spec), []);
    }
}
