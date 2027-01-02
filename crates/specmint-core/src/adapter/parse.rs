use std::collections::HashSet;

use indexmap::IndexMap;
use openapiv3::{
    AdditionalProperties, IntegerFormat, NumberFormat, OpenAPI, Parameter,
    ParameterSchemaOrContent, PathStyle, QueryStyle, ReferenceOr, Schema, SchemaKind, StatusCode,
    StringFormat, Type, VariantOrUnknownOrEmpty,
};
use serde_json::{Map, Value};

use crate::adapter::all_of::{
    Folded, TYPE_LIST_MARK, fold_all_of_constraints, listed, only_constrains, write_whole_limits,
};
use crate::adapter::discriminator::{Inheritance, narrow_inherited_children};
use crate::adapter::model::*;
use crate::adapter::reuse::ComponentShapes;
use crate::adapter::scope::{Scope, rewrite_nodes};
use crate::adapter::swagger::{convert_swagger, is_swagger};
use crate::adapter::validate::{
    Origins, SpecFindings, SpecNote, SpecProblem, discriminator_findings, index,
    inheritance_findings, key, nullable_item_findings, problems_message, validate_located,
};
use crate::config::Validation;
use crate::error::{Error, Result};

pub fn parse_openapi(bytes: &[u8]) -> Result<ParsedSpec> {
    Ok(convert_spec_reporting(load_spec(bytes)?.folded()?.spec)?.parsed)
}

pub fn parse_and_validate(
    bytes: &[u8],
    validation: Validation,
) -> Result<(ParsedSpec, SpecFindings)> {
    let Loaded {
        source,
        doc,
        spec,
        rewritten,
        conversion,
    } = load_spec(bytes)?;
    let swagger = conversion.is_some();
    let mut findings = conversion.unwrap_or_default();
    if validation == Validation::Off {
        findings.problems.clear();
        findings.notes.clear();
    } else {
        let validated = validate_located(&spec, &source, &findings.origins);
        findings.merge(validated);
    }
    let FoldedSpec { spec, notes } = folded_spec(&rewritten, spec)?;
    let Converted {
        parsed,
        inheritance,
        alias_loops,
    } = convert_spec_reporting(spec)?;
    if validation != Validation::Off {
        let mut converted = inheritance_findings(&inheritance);
        converted.notes.extend(notes);
        converted
            .problems
            .extend(alias_loops.iter().map(|names| alias_loop_problem(names)));
        converted.problems.extend(component_loop_problems(&doc));
        converted.merge(discriminator_findings(&doc, &parsed));
        converted.merge(nullable_item_findings(&doc, swagger));
        findings.origins.locate(&mut converted);
        findings.merge(converted);
    }
    if validation == Validation::Strict && !findings.problems.is_empty() {
        return Err(Error::adapter(problems_message(&findings.problems)));
    }
    Ok((parsed, findings))
}

struct Loaded {
    source: Value,
    doc: Value,
    spec: OpenAPI,
    rewritten: Value,
    conversion: Option<SpecFindings>,
}

impl Loaded {
    fn folded(self) -> Result<FoldedSpec> {
        folded_spec(&self.rewritten, self.spec)
    }
}

struct FoldedSpec {
    spec: OpenAPI,
    notes: Vec<SpecNote>,
}

fn folded_spec(rewritten: &Value, spec: OpenAPI) -> Result<FoldedSpec> {
    Ok(match fold_all_of_constraints(rewritten) {
        Some(Folded { doc, notes }) => FoldedSpec {
            spec: serde_json::from_value(doc)?,
            notes,
        },
        None => FoldedSpec {
            spec,
            notes: Vec::new(),
        },
    })
}

fn load_spec(bytes: &[u8]) -> Result<Loaded> {
    let source = load_document(bytes)?;
    let (doc, conversion) = if is_swagger(&source) {
        let (doc, findings) = convert_swagger(&source);
        (doc, Some(findings))
    } else {
        (source.clone(), None)
    };
    let origins = conversion.as_ref().map(|findings| &findings.origins);
    let (spec, rewritten) = deserialize_openapi(&doc, origins)?;
    Ok(Loaded {
        source,
        doc,
        spec,
        rewritten,
        conversion,
    })
}

fn deserialize_openapi(original: &Value, origins: Option<&Origins>) -> Result<(OpenAPI, Value)> {
    let mut doc = original.clone();
    order_keys_as_javascript_does(&mut doc);
    rewrite_nodes(&mut doc, Scope::Document, &mut rewrite_to_3_0);
    mark_stated_encoding_flags(&mut doc);
    mark_binary_content(&mut doc);
    mark_mutual_tls(&mut doc);

    let bytes = serde_json::to_vec(&doc)?;
    let mut de = serde_json::Deserializer::from_slice(&bytes);
    let spec = serde_path_to_error::deserialize(&mut de).map_err(|e| {
        if let Some(location) = operation_callback_ref(original) {
            return Error::adapter(format!(
                "callback $ref at operation level is not supported yet (at {location}); declare the callback inline"
            ));
        }
        let Some(origins) = origins else {
            return Error::adapter(format!(
                "failed to deserialize OpenAPI 3.0 document at `{}`: {e}",
                e.path()
            ));
        };
        let location = origins.source(&path_location(e.path()));
        let message = e.inner().to_string();
        let reason = message
            .rsplit_once(" at line ")
            .map_or(message.as_str(), |(reason, _)| reason);
        Error::adapter(format!(
            "failed to deserialize Swagger 2.0 document at `{location}`: {reason}"
        ))
    })?;
    Ok((spec, doc))
}

fn path_location(path: &serde_path_to_error::Path) -> String {
    use serde_path_to_error::Segment;
    path.iter()
        .fold(String::new(), |location, segment| match segment {
            Segment::Map { key: name } => key(&location, name),
            Segment::Seq { index: i } => index(&location, *i),
            Segment::Enum { .. } | Segment::Unknown => location,
        })
}

fn operation_callback_ref(doc: &Value) -> Option<String> {
    let paths = doc.get("paths")?.as_object()?;
    for (path, item) in paths {
        let Some(item) = item.as_object() else {
            continue;
        };
        for (method, operation) in item {
            let Some(callbacks) = operation.get("callbacks").and_then(Value::as_object) else {
                continue;
            };
            for (name, callback) in callbacks {
                if callback.get("$ref").is_some_and(Value::is_string) {
                    return Some(format!("paths[{path:?}].{method}.callbacks.{name}"));
                }
            }
        }
    }
    None
}

struct Converted {
    parsed: ParsedSpec,
    inheritance: Inheritance,
    alias_loops: Vec<Vec<String>>,
}

fn convert_spec_reporting(spec: OpenAPI) -> Result<Converted> {
    let meta = SpecMeta {
        title: Some(spec.info.title.clone()),
        version: Some(spec.info.version.clone()),
        openapi: Some(spec.openapi.clone()),
    };

    let mut schemas = IndexMap::new();
    let mut bases = IndexMap::new();
    if let Some(components) = &spec.components {
        for (name, schema_or_ref) in &components.schemas {
            schemas.insert(name.clone(), convert_ref_or_schema(schema_or_ref, name)?);
            if let Some(discriminator) = base_discriminator(schema_or_ref) {
                bases.insert(name.clone(), discriminator);
            }
        }
    }
    let alias_loops = break_alias_loops(&mut schemas);
    let inheritance = narrow_inherited_children(&mut schemas, &bases);

    let components = ComponentLookup::from_spec(&spec);
    let security_schemes = spec
        .components
        .iter()
        .flat_map(|components| &components.security_schemes)
        .filter_map(|(name, scheme)| {
            let scheme = resolve_ref_or(scheme, |reference| components.security_scheme(reference))?;
            Some((name.clone(), convert_security_scheme(scheme)))
        })
        .collect();
    let global_security = spec.security.clone().unwrap_or_default();

    let mut operations = Vec::new();
    for (path, path_item_ref) in spec.paths.iter() {
        let Some(path_item) = path_item_ref.as_item() else {
            continue;
        };
        for (method, op) in path_item.iter() {
            operations.push(convert_operation(
                path,
                method,
                op,
                path_item,
                &global_security,
                &components,
            )?);
        }
    }

    Ok(Converted {
        parsed: ParsedSpec {
            meta,
            schemas,
            operations,
            security_schemes,
            servers: spec.servers.iter().map(server_node).collect(),
            base_url: None,
        },
        inheritance,
        alias_loops,
    })
}

fn break_alias_loops(schemas: &mut SchemaMap) -> Vec<Vec<String>> {
    let loops = ref_loops(schemas.keys(), |name| match schemas.get(name) {
        Some(SchemaNode::Ref { name }) => Some(name),
        _ => None,
    });
    for name in loops.iter().flatten() {
        schemas.insert(name.clone(), SchemaNode::Unknown { description: None });
    }
    loops
}

fn ref_loops<'a>(
    names: impl Iterator<Item = &'a String>,
    target: impl Fn(&'a str) -> Option<&'a str>,
) -> Vec<Vec<String>> {
    let mut loops = Vec::new();
    let mut followed: HashSet<&str> = HashSet::new();
    for start in names {
        let mut chain: Vec<&str> = Vec::new();
        let mut next = Some(start.as_str());
        while let Some(name) = next.filter(|name| followed.insert(name)) {
            chain.push(name);
            next = target(name);
        }
        if let Some(first) = chain.iter().position(|name| Some(*name) == next) {
            loops.push(chain[first..].iter().map(ToString::to_string).collect());
        }
    }
    loops
}

fn component_loop_problems(doc: &Value) -> Vec<SpecProblem> {
    let sections = doc.get("components").and_then(Value::as_object);
    sections
        .into_iter()
        .flatten()
        .filter(|(kind, _)| *kind != "schemas" && !kind.starts_with("x-"))
        .filter_map(|(kind, entries)| Some((kind, entries.as_object()?)))
        .flat_map(|(kind, entries)| {
            let loops = ref_loops(entries.keys(), |name| {
                component_ref_name(entries.get(name)?.get("$ref")?.as_str()?, kind)
            });
            loops.into_iter().map(move |names| {
                let message = match quoted(&names).as_slice() {
                    [only] => format!("{only} is a $ref to itself, so it is ignored"),
                    several => format!(
                        "{} are $refs to each other, so they are ignored",
                        listed(several)
                    ),
                };
                SpecProblem::new(message, key(&key("components", kind), &names[0]))
            })
        })
        .collect()
}

fn quoted(names: &[String]) -> Vec<String> {
    names.iter().map(|name| format!("`{name}`")).collect()
}

fn alias_loop_problem(names: &[String]) -> SpecProblem {
    let message = match quoted(names).as_slice() {
        [only] => format!("schema {only} is a $ref to itself, so it has no type"),
        several => format!(
            "schemas {} are $refs to each other, so they have no type",
            listed(several)
        ),
    };
    SpecProblem::new(message, key("components.schemas", &names[0]))
}

fn base_discriminator(schema: &ReferenceOr<Schema>) -> Option<Discriminator> {
    let ReferenceOr::Item(schema) = schema else {
        return None;
    };
    let union = match &schema.schema_kind {
        SchemaKind::OneOf { .. } | SchemaKind::AnyOf { .. } => true,
        SchemaKind::Any(any) => !any.one_of.is_empty() || !any.any_of.is_empty(),
        _ => false,
    };
    if union {
        return None;
    }
    schema
        .schema_data
        .discriminator
        .as_ref()
        .map(convert_discriminator)
}

struct ComponentLookup<'a> {
    components: Option<&'a openapiv3::Components>,
    shapes: ComponentShapes,
}

impl<'a> ComponentLookup<'a> {
    fn from_spec(spec: &'a OpenAPI) -> Self {
        Self {
            components: spec.components.as_ref(),
            shapes: spec
                .components
                .as_ref()
                .map(|components| ComponentShapes::new(&components.schemas))
                .unwrap_or_default(),
        }
    }

    fn parameter(&self, reference: &str) -> Option<&Parameter> {
        followed_ref(&self.components?.parameters, reference, "parameters")
    }

    fn request_body(&self, reference: &str) -> Option<&openapiv3::RequestBody> {
        followed_ref(&self.components?.request_bodies, reference, "requestBodies")
    }

    fn header(&self, reference: &str) -> Option<&openapiv3::Header> {
        followed_ref(&self.components?.headers, reference, "headers")
    }

    fn security_scheme(&self, reference: &str) -> Option<&openapiv3::SecurityScheme> {
        followed_ref(
            &self.components?.security_schemes,
            reference,
            "securitySchemes",
        )
    }

    fn example(&self, reference: &str) -> Option<&openapiv3::Example> {
        followed_ref(&self.components?.examples, reference, "examples")
    }

    fn schema(&self, reference: &str) -> Option<&Schema> {
        followed_ref(&self.components?.schemas, reference, "schemas")
    }

    fn identical_components(&self, schema: &ReferenceOr<Schema>) -> Vec<String> {
        self.components
            .map(|components| {
                self.shapes
                    .identical_components(schema, &components.schemas)
            })
            .unwrap_or_default()
    }

    fn schema_example(&self, schema: &ReferenceOr<Schema>) -> Option<Value> {
        let schema = match schema {
            ReferenceOr::Item(schema) => Some(schema),
            ReferenceOr::Reference { reference } => self.schema(reference),
        };
        schema?.schema_data.example.clone()
    }

    fn resolve_example<'e>(
        &'e self,
        example: &'e ReferenceOr<openapiv3::Example>,
    ) -> Option<&'e openapiv3::Example> {
        match example {
            ReferenceOr::Item(example) => Some(example),
            ReferenceOr::Reference { reference } => self.example(reference),
        }
    }

    fn response(&self, reference: &str) -> Option<&openapiv3::Response> {
        followed_ref(&self.components?.responses, reference, "responses")
    }
}

fn component_ref_name<'a>(reference: &'a str, kind: &str) -> Option<&'a str> {
    let prefix = format!("#/components/{kind}/");
    reference
        .strip_prefix(&prefix)
        .or_else(|| reference.strip_prefix(&format!("/components/{kind}/")))
        .filter(|n| !n.is_empty() && !n.contains('/'))
}

fn followed_ref<'a, T>(
    entries: &'a IndexMap<String, ReferenceOr<T>>,
    reference: &str,
    kind: &str,
) -> Option<&'a T> {
    let mut name = component_ref_name(reference, kind)?;
    for _ in 0..entries.len() {
        match entries.get(name)? {
            ReferenceOr::Item(item) => return Some(item),
            ReferenceOr::Reference { reference } => name = component_ref_name(reference, kind)?,
        }
    }
    None
}

fn resolve_ref_or<'a, T>(
    node: &'a ReferenceOr<T>,
    resolve_ref: impl Fn(&str) -> Option<&'a T>,
) -> Option<&'a T> {
    match node {
        ReferenceOr::Item(item) => Some(item),
        ReferenceOr::Reference { reference } => resolve_ref(reference),
    }
}

fn load_document(bytes: &[u8]) -> Result<Value> {
    if looks_like_json(bytes) {
        Ok(serde_json::from_slice(bytes)?)
    } else {
        let yaml: serde_yaml::Value = serde_yaml::from_slice(bytes)?;
        Ok(serde_json::to_value(yaml)?)
    }
}

fn order_keys_as_javascript_does(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if map.keys().any(|key| array_index(key).is_some()) {
                let mut entries: Vec<(String, Value)> = std::mem::take(map).into_iter().collect();
                entries.sort_by_key(|(key, _)| array_index(key).map_or((1, 0), |index| (0, index)));
                map.extend(entries);
            }
            for child in map.values_mut() {
                order_keys_as_javascript_does(child);
            }
        }
        Value::Array(items) => {
            for child in items {
                order_keys_as_javascript_does(child);
            }
        }
        _ => {}
    }
}

const STATED_ENCODING_FLAGS: [(&str, &str); 2] = [
    ("explode", "x-specmint-explode"),
    ("allowReserved", "x-specmint-allow-reserved"),
];

fn mark_stated_encoding_flags(doc: &mut Value) {
    let Some(root) = doc.as_object_mut() else {
        return;
    };
    let mut bodies: Vec<&mut Value> = Vec::new();
    for (key, value) in root.iter_mut() {
        match key.as_str() {
            "paths" => bodies.extend(
                value
                    .as_object_mut()
                    .into_iter()
                    .flat_map(|paths| paths.values_mut())
                    .filter_map(Value::as_object_mut)
                    .flat_map(|item| item.values_mut())
                    .filter_map(|operation| operation.get_mut("requestBody")),
            ),
            "components" => bodies.extend(
                value
                    .get_mut("requestBodies")
                    .and_then(Value::as_object_mut)
                    .into_iter()
                    .flat_map(|bodies| bodies.values_mut()),
            ),
            _ => {}
        }
    }
    let encodings = bodies
        .into_iter()
        .filter_map(|body| body.get_mut("content").and_then(Value::as_object_mut))
        .flat_map(|content| content.values_mut())
        .filter_map(|media| media.get_mut("encoding").and_then(Value::as_object_mut))
        .flat_map(|encoding| encoding.values_mut())
        .filter_map(Value::as_object_mut);
    for encoding in encodings {
        for (flag, mark) in STATED_ENCODING_FLAGS {
            if let Some(value) = encoding.get(flag).filter(|value| value.is_boolean()) {
                let value = value.clone();
                encoding.insert(mark.to_string(), value);
            }
        }
    }
}

fn mark_binary_content(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(mark_binary_content),
        Value::Object(object) => {
            if holds_raw_bytes(object) {
                object.insert("type".to_string(), Value::from("string"));
                object.insert("format".to_string(), Value::from("binary"));
            }
            object.values_mut().for_each(mark_binary_content);
        }
        _ => {}
    }
}

fn holds_raw_bytes(schema: &serde_json::Map<String, Value>) -> bool {
    let Some(media_type) = schema.get("contentMediaType").and_then(Value::as_str) else {
        return false;
    };
    let media_type = MediaType::parse(media_type);
    let is_text = media_type.is_json()
        || media_type.essence().starts_with("text/")
        || ["xml", "+xml", "yaml"]
            .iter()
            .any(|suffix| media_type.subtype().ends_with(suffix));
    let encoding = schema.get("contentEncoding").and_then(Value::as_str);
    !is_text
        && matches!(encoding, None | Some("binary"))
        && !schema.contains_key("format")
        && match schema.get("type") {
            Some(kind) => kind == "string",
            None => !["properties", "items", "$ref", "allOf", "oneOf", "anyOf"]
                .iter()
                .any(|key| schema.contains_key(*key)),
        }
}

fn body_encoding(encoding: &openapiv3::Encoding) -> BodyEncoding {
    let stated = |flag: &str| {
        STATED_ENCODING_FLAGS
            .iter()
            .find(|(name, _)| *name == flag)
            .and_then(|(_, mark)| encoding.extensions.get(*mark))
            .and_then(Value::as_bool)
    };
    BodyEncoding {
        content_type: encoding.content_type.clone(),
        style: encoding
            .style
            .as_ref()
            .map(|style| query_style(style).unwrap_or(ParameterStyle::Form)),
        explode: stated("explode"),
        allow_reserved: stated("allowReserved"),
        headers: encoding
            .headers
            .keys()
            .filter(|name| !name.eq_ignore_ascii_case("content-type"))
            .cloned()
            .collect(),
    }
}

fn array_index(key: &str) -> Option<u32> {
    let index: u32 = key.parse().ok()?;
    (index < u32::MAX && index.to_string() == key).then_some(index)
}

fn looks_like_json(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|b| *b == b'{' || *b == b'[')
}

pub(crate) fn read_schema(schema: &Value) -> Option<SchemaNode> {
    let mut schema = schema.clone();
    rewrite_nodes(&mut schema, Scope::Node, &mut rewrite_to_3_0);
    let schema: ReferenceOr<Schema> = serde_json::from_value(schema).ok()?;
    convert_ref_or_schema(&schema, "").ok()
}

fn rewrite_to_3_0(schema: &mut Map<String, Value>) {
    rewrite_const_to_enum(schema);
    rewrite_type_list(schema);
    rewrite_numeric_exclusive_bounds(schema);
    write_whole_limits(schema);
}

fn rewrite_const_to_enum(schema: &mut Map<String, Value>) {
    if let Some(value) = schema.shift_remove("const") {
        if !schema.contains_key("enum") {
            schema.insert("enum".into(), Value::Array(vec![value]));
        }
        schema.insert("x-const".into(), Value::Bool(true));
    }
}

fn rewrite_type_list(schema: &mut Map<String, Value>) {
    let Some(Value::Array(listed)) = schema.get("type") else {
        return;
    };
    let Some(listed) = listed
        .iter()
        .map(|kind| kind.as_str().map(str::to_string))
        .collect::<Option<Vec<String>>>()
    else {
        return;
    };
    let has_number = listed.iter().any(|kind| kind == "number");
    let mut kinds: Vec<String> = Vec::new();
    for kind in &listed {
        let covered = kind == "integer" && has_number;
        if kind != "null" && !covered && !kinds.contains(kind) {
            kinds.push(kind.clone());
        }
    }
    let nullable = listed.iter().any(|kind| kind == "null");
    if kinds.is_empty() && !nullable {
        return;
    }
    if nullable && !kinds.is_empty() {
        schema.insert("nullable".into(), Value::Bool(true));
    }
    if kinds.len() < 2 {
        let kind = kinds.pop().unwrap_or_else(|| "null".to_string());
        schema.insert("type".into(), Value::String(kind));
        return;
    }
    schema.shift_remove("type");
    let decided = ["enum", "oneOf", "anyOf"]
        .iter()
        .any(|keyword| schema.contains_key(*keyword));
    let constraints = match schema.get("allOf") {
        None => None,
        Some(Value::Array(all)) if !decided && all.iter().all(only_constrains) => {
            schema.shift_remove("allOf")
        }
        Some(_) => return,
    };
    if decided {
        return;
    }
    let mut member = Map::new();
    if let Some(Value::Array(mut all)) = constraints {
        for described in all.iter_mut().filter_map(Value::as_object_mut) {
            if let Some(description) = described.shift_remove("description") {
                schema.entry("description").or_insert(description);
            }
        }
        all.retain(|constraint| constraint.as_object().is_some_and(|all| !all.is_empty()));
        if !all.is_empty() {
            member.insert("allOf".into(), Value::Array(all));
        }
    }
    let mut members: Vec<Map<String, Value>> = kinds
        .iter()
        .map(|kind| {
            let mut member = member.clone();
            member.insert("type".into(), Value::from(kind.as_str()));
            member
        })
        .collect();
    let keywords: Vec<String> = schema.keys().cloned().collect();
    for keyword in keywords {
        let owners = keyword_types(&keyword, &schema[&keyword]);
        if owners.is_empty() {
            continue;
        }
        let Some(value) = schema.shift_remove(&keyword) else {
            continue;
        };
        for (kind, member) in kinds.iter().zip(&mut members) {
            if owners.contains(&kind.as_str()) {
                member.insert(keyword.clone(), value.clone());
            }
        }
    }
    let members = members.into_iter().map(Value::Object).collect();
    schema.insert("anyOf".into(), Value::Array(members));
    schema.insert(TYPE_LIST_MARK.into(), Value::Bool(true));
}

pub(super) fn keyword_types(keyword: &str, value: &Value) -> &'static [&'static str] {
    match keyword {
        "pattern" | "minLength" | "maxLength" | "contentMediaType" | "contentEncoding" => {
            &["string"]
        }
        "multipleOf" | "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum" => {
            &["number", "integer"]
        }
        "format" => match value.as_str() {
            Some("int32" | "int64" | "float" | "double") => &["number", "integer"],
            _ => &["string"],
        },
        "properties" | "required" | "additionalProperties" | "minProperties" | "maxProperties" => {
            &["object"]
        }
        "items" | "minItems" | "maxItems" | "uniqueItems" => &["array"],
        _ => &[],
    }
}

fn rewrite_numeric_exclusive_bounds(schema: &mut Map<String, Value>) {
    for (exclusive_key, bound_key, tighter) in [
        (
            "exclusiveMinimum",
            "minimum",
            f64::ge as fn(&f64, &f64) -> bool,
        ),
        ("exclusiveMaximum", "maximum", f64::le),
    ] {
        let Some(exclusive) = schema.get(exclusive_key).and_then(Value::as_f64) else {
            continue;
        };
        let inclusive = schema.get(bound_key).and_then(Value::as_f64);
        if inclusive.is_none_or(|inclusive| tighter(&exclusive, &inclusive)) {
            let number = schema.shift_remove(exclusive_key).unwrap_or(Value::Null);
            schema.insert(bound_key.into(), number);
            schema.insert(exclusive_key.into(), Value::Bool(true));
        } else {
            schema.shift_remove(exclusive_key);
        }
    }
}

fn convert_operation(
    path: &str,
    method: &str,
    op: &openapiv3::Operation,
    path_item: &openapiv3::PathItem,
    global_security: &[openapiv3::SecurityRequirement],
    components: &ComponentLookup<'_>,
) -> Result<OperationNode> {
    let operation_id = op
        .operation_id
        .clone()
        .unwrap_or_else(|| synthesize_operation_id(method, path));

    let mut parameters = Vec::new();
    for param in path_item.parameters.iter().chain(op.parameters.iter()) {
        if let Some(p) = convert_parameter(param, components)? {
            if let Some(existing) = parameters
                .iter()
                .position(|e: &ParameterNode| e.name == p.name && e.location == p.location)
            {
                parameters[existing] = p;
            } else {
                parameters.push(p);
            }
        }
    }

    let body = match &op.request_body {
        Some(ReferenceOr::Item(body)) => Some(body),
        Some(ReferenceOr::Reference { reference }) => components.request_body(reference),
        None => None,
    };
    let request_body_required = body.is_some_and(|body| body.required);
    let request_content = match body {
        Some(body) => media_contents(&body.content, &format!("{operation_id}Request"), components)?,
        None => Vec::new(),
    };
    let request_body = default_content(&request_content).and_then(|content| content.schema.clone());

    let mut responses = IndexMap::new();
    let mut response_content = IndexMap::new();
    let mut response_headers = IndexMap::new();
    let statuses = op
        .responses
        .responses
        .iter()
        .map(|(code, response)| (status_code_key(code), response))
        .chain(
            op.responses
                .default
                .iter()
                .map(|response| ("default".to_string(), response)),
        );
    for (code_key, response) in statuses {
        let hint_name = if code_key == "default" {
            format!("{operation_id}Default")
        } else {
            format!("{operation_id}{code_key}")
        };
        let resolved = match response {
            ReferenceOr::Item(resp) => Some(resp),
            ReferenceOr::Reference { reference } => components.response(reference),
        };
        responses.insert(code_key.clone(), response_schema(resolved, &hint_name)?);
        if let Some(resp) = resolved {
            let content = media_contents(&resp.content, &hint_name, components)?;
            if !content.is_empty() {
                response_content.insert(code_key.clone(), content);
            }
            let headers = convert_response_headers(&resp.headers, components)?;
            if !headers.is_empty() {
                response_headers.insert(code_key, headers);
            }
        }
    }

    Ok(OperationNode {
        operation_id,
        method: method.to_ascii_lowercase(),
        path: path.to_string(),
        tags: op.tags.clone(),
        parameters,
        request_body,
        request_body_required,
        request_content,
        responses,
        response_content,
        response_headers,
        security: op
            .security
            .clone()
            .unwrap_or_else(|| global_security.to_vec()),
        servers: if op.servers.is_empty() {
            &path_item.servers
        } else {
            &op.servers
        }
        .iter()
        .map(server_url)
        .collect(),
    })
}

const MUTUAL_TLS_MARK: &str = "x-specmint-mutual-tls";

fn mark_mutual_tls(doc: &mut Value) {
    let schemes = doc
        .get_mut("components")
        .and_then(|components| components.get_mut("securitySchemes"))
        .and_then(Value::as_object_mut);
    for scheme in schemes.into_iter().flat_map(|schemes| schemes.values_mut()) {
        if let Some(scheme) = scheme.as_object_mut()
            && scheme.get("type").and_then(Value::as_str) == Some("mutualTLS")
        {
            scheme.insert("type".into(), Value::from("http"));
            scheme.insert("scheme".into(), Value::from("mutualTLS"));
            scheme.insert(MUTUAL_TLS_MARK.into(), Value::Bool(true));
        }
    }
}

fn convert_security_scheme(scheme: &openapiv3::SecurityScheme) -> SecurityScheme {
    use openapiv3::{APIKeyLocation, SecurityScheme as Source};
    match scheme {
        Source::APIKey { location, name, .. } => SecurityScheme::ApiKey {
            name: name.clone(),
            location: match location {
                APIKeyLocation::Header => ApiKeyLocation::Header,
                APIKeyLocation::Query => ApiKeyLocation::Query,
                APIKeyLocation::Cookie => ApiKeyLocation::Cookie,
            },
        },
        Source::HTTP { extensions, .. } if extensions.contains_key(MUTUAL_TLS_MARK) => {
            SecurityScheme::MutualTls
        }
        Source::HTTP { scheme, .. } => SecurityScheme::Http {
            scheme: scheme.clone(),
        },
        Source::OAuth2 { flows, .. } => {
            let implicit = flows.implicit.as_ref().map(|flow| {
                (
                    Some(&flow.authorization_url),
                    None,
                    flow.refresh_url.as_ref(),
                )
            });
            let password = flows
                .password
                .as_ref()
                .map(|flow| (None, Some(&flow.token_url), flow.refresh_url.as_ref()));
            let client_credentials = flows
                .client_credentials
                .as_ref()
                .map(|flow| (None, Some(&flow.token_url), flow.refresh_url.as_ref()));
            let authorization_code = flows.authorization_code.as_ref().map(|flow| {
                (
                    Some(&flow.authorization_url),
                    Some(&flow.token_url),
                    flow.refresh_url.as_ref(),
                )
            });
            let converted = [
                ("implicit", implicit),
                ("password", password),
                ("clientCredentials", client_credentials),
                ("authorizationCode", authorization_code),
            ]
            .into_iter()
            .filter_map(|(name, flow)| {
                let (authorization_url, token_url, refresh_url) = flow?;
                let flow = OAuthFlow {
                    authorization_url: authorization_url.cloned(),
                    token_url: token_url.cloned(),
                    refresh_url: refresh_url.cloned(),
                };
                Some((name.to_string(), flow))
            })
            .collect();
            SecurityScheme::OAuth2 { flows: converted }
        }
        Source::OpenIDConnect {
            open_id_connect_url,
            ..
        } => SecurityScheme::OpenIdConnect {
            url: open_id_connect_url.clone(),
        },
    }
}

fn server_node(server: &openapiv3::Server) -> ServerNode {
    ServerNode {
        url: server.url.clone(),
        variables: server
            .variables
            .iter()
            .flatten()
            .map(|(name, variable)| {
                (
                    name.clone(),
                    ServerVariable {
                        default: variable.default.clone(),
                        allowed: variable.enumeration.clone(),
                    },
                )
            })
            .collect(),
    }
}

fn server_url(server: &openapiv3::Server) -> String {
    let mut url = server.url.clone();
    for (name, variable) in server.variables.iter().flatten() {
        url = url.replace(&format!("{{{name}}}"), &variable.default);
    }
    url
}

fn response_schema(resolved: Option<&openapiv3::Response>, hint_name: &str) -> Result<SchemaNode> {
    match resolved {
        Some(resp) => {
            if let Some(schema) = first_media_schema(&resp.content) {
                convert_ref_or_schema(schema, hint_name)
            } else {
                Ok(SchemaNode::Unknown {
                    description: Some(resp.description.clone()).filter(|s| !s.is_empty()),
                })
            }
        }
        None => Ok(SchemaNode::Unknown { description: None }),
    }
}

fn example_values(
    inline: Option<&Value>,
    examples: &IndexMap<String, ReferenceOr<openapiv3::Example>>,
    format: &ParameterSchemaOrContent,
    components: &ComponentLookup<'_>,
) -> Vec<Value> {
    let named = |examples: &IndexMap<String, ReferenceOr<openapiv3::Example>>| {
        examples
            .values()
            .filter_map(|example| components.resolve_example(example))
            .filter_map(|example| example.value.clone())
            .collect::<Vec<_>>()
    };
    let mut values: Vec<Value> = inline.cloned().into_iter().collect();
    values.extend(named(examples));
    match format {
        ParameterSchemaOrContent::Schema(schema) => {
            values.extend(components.schema_example(schema));
        }
        ParameterSchemaOrContent::Content(content) => {
            for media in content.values() {
                values.extend(media.example.clone());
                values.extend(named(&media.examples));
                values.extend(
                    media
                        .schema
                        .as_ref()
                        .and_then(|schema| components.schema_example(schema)),
                );
            }
        }
    }
    values
}

fn external_example_urls(
    examples: &IndexMap<String, ReferenceOr<openapiv3::Example>>,
    format: &ParameterSchemaOrContent,
    components: &ComponentLookup<'_>,
) -> Vec<String> {
    let content = match format {
        ParameterSchemaOrContent::Content(content) => Some(content),
        ParameterSchemaOrContent::Schema(_) => None,
    };
    std::iter::once(examples)
        .chain(
            content
                .into_iter()
                .flatten()
                .map(|(_, media)| &media.examples),
        )
        .flat_map(IndexMap::values)
        .filter_map(|example| components.resolve_example(example))
        .filter(|example| example.value.is_none())
        .filter_map(|example| example.external_value.clone())
        .collect()
}

fn media_examples(
    media: &openapiv3::MediaType,
    components: &ComponentLookup<'_>,
) -> Vec<MediaExample> {
    let inline = media.example.clone().map(|value| MediaExample {
        name: None,
        value: Some(value),
        external_value: None,
    });
    let named = media.examples.iter().filter_map(|(name, example)| {
        let example = components.resolve_example(example)?;
        Some(MediaExample {
            name: Some(name.clone()),
            value: example.value.clone(),
            external_value: example.external_value.clone(),
        })
    });
    inline.into_iter().chain(named).collect()
}

fn media_contents(
    content: &IndexMap<String, openapiv3::MediaType>,
    hint_name: &str,
    components: &ComponentLookup<'_>,
) -> Result<Vec<MediaContent>> {
    content
        .iter()
        .map(|(content_type, media)| {
            Ok(MediaContent {
                content_type: content_type.clone(),
                schema: media
                    .schema
                    .as_ref()
                    .map(|schema| convert_ref_or_schema(schema, hint_name))
                    .transpose()?,
                encoding: media
                    .encoding
                    .iter()
                    .map(|(property, encoding)| (property.clone(), body_encoding(encoding)))
                    .collect(),
                examples: media_examples(media, components),
                schema_example: media
                    .schema
                    .as_ref()
                    .and_then(|schema| components.schema_example(schema)),
                identical_components: media
                    .schema
                    .as_ref()
                    .map(|schema| components.identical_components(schema))
                    .unwrap_or_default(),
            })
        })
        .collect()
}

fn convert_response_headers(
    headers: &IndexMap<String, ReferenceOr<openapiv3::Header>>,
    components: &ComponentLookup<'_>,
) -> Result<Vec<ParameterNode>> {
    let mut out = Vec::new();
    for (name, header) in headers {
        if name.eq_ignore_ascii_case("content-type") {
            continue;
        }
        let resolved = match header {
            ReferenceOr::Item(header) => Some(header),
            ReferenceOr::Reference { reference } => components.header(reference),
        };
        let Some(header) = resolved else {
            continue;
        };
        let schema = parameter_schema(&header.format, name)?;
        out.push(ParameterNode {
            name: name.clone(),
            location: ParameterLocation::Header,
            required: header.required,
            schema,
            style: None,
            explode: None,
            allow_reserved: false,
            content_type: parameter_content_type(&header.format),
            spec_name: None,
            examples: example_values(
                header.example.as_ref(),
                &header.examples,
                &header.format,
                components,
            ),
            external_examples: external_example_urls(&header.examples, &header.format, components),
        });
    }
    Ok(out)
}

fn status_code_key(code: &StatusCode) -> String {
    match code {
        StatusCode::Code(n) => n.to_string(),
        StatusCode::Range(n) => format!("{n}XX"),
    }
}

fn first_media_schema(
    content: &IndexMap<String, openapiv3::MediaType>,
) -> Option<&ReferenceOr<Schema>> {
    if let Some(json) = content.get("application/json") {
        return json.schema.as_ref();
    }
    content.values().find_map(|m| m.schema.as_ref())
}

fn convert_parameter(
    param: &ReferenceOr<Parameter>,
    components: &ComponentLookup<'_>,
) -> Result<Option<ParameterNode>> {
    let resolved = match param {
        ReferenceOr::Item(p) => Some(p),
        ReferenceOr::Reference { reference } => components.parameter(reference),
    };
    let Some(param) = resolved else {
        return Ok(None);
    };

    let (location, data, style, allow_reserved) = match param {
        Parameter::Query {
            parameter_data,
            style,
            allow_reserved,
            ..
        } => (
            ParameterLocation::Query,
            parameter_data,
            query_style(style),
            *allow_reserved,
        ),
        Parameter::Header { parameter_data, .. } => {
            (ParameterLocation::Header, parameter_data, None, false)
        }
        Parameter::Path {
            parameter_data,
            style,
        } => (
            ParameterLocation::Path,
            parameter_data,
            path_style(style),
            false,
        ),
        Parameter::Cookie { parameter_data, .. } => {
            (ParameterLocation::Cookie, parameter_data, None, false)
        }
    };

    let required = data.required || location == ParameterLocation::Path;
    let schema = parameter_schema(&data.format, &data.name)?;

    Ok(Some(ParameterNode {
        name: data.name.clone(),
        location,
        required,
        schema,
        style,
        explode: data.explode,
        allow_reserved,
        content_type: parameter_content_type(&data.format),
        spec_name: None,
        examples: example_values(
            data.example.as_ref(),
            &data.examples,
            &data.format,
            components,
        ),
        external_examples: external_example_urls(&data.examples, &data.format, components),
    }))
}

fn query_style(style: &QueryStyle) -> Option<ParameterStyle> {
    match style {
        QueryStyle::Form => None,
        QueryStyle::SpaceDelimited => Some(ParameterStyle::SpaceDelimited),
        QueryStyle::PipeDelimited => Some(ParameterStyle::PipeDelimited),
        QueryStyle::DeepObject => Some(ParameterStyle::DeepObject),
    }
}

fn path_style(style: &PathStyle) -> Option<ParameterStyle> {
    match style {
        PathStyle::Simple => None,
        PathStyle::Label => Some(ParameterStyle::Label),
        PathStyle::Matrix => Some(ParameterStyle::Matrix),
    }
}

fn parameter_content_type(format: &ParameterSchemaOrContent) -> Option<String> {
    let ParameterSchemaOrContent::Content(content) = format else {
        return None;
    };
    content
        .get_key_value("application/json")
        .or_else(|| content.iter().find(|(_, media)| media.schema.is_some()))
        .or_else(|| content.first())
        .map(|(content_type, _)| content_type.clone())
}

fn parameter_schema(format: &ParameterSchemaOrContent, name: &str) -> Result<SchemaNode> {
    Ok(match format {
        ParameterSchemaOrContent::Schema(schema) => convert_ref_or_schema(schema, name)?,
        ParameterSchemaOrContent::Content(content) => first_media_schema(content)
            .map(|s| convert_ref_or_schema(s, name))
            .transpose()?
            .unwrap_or_else(|| {
                primitive(
                    PrimitiveKind::String,
                    None,
                    Constraints::default(),
                    false,
                    None,
                )
            }),
    })
}

fn length_bounds(min: Option<usize>, max: Option<usize>) -> LengthBounds {
    LengthBounds {
        min: min.map(|len| len as u32),
        max: max.map(|len| len as u32),
    }
}

fn primitive(
    primitive: PrimitiveKind,
    format: Option<String>,
    constraints: Constraints,
    nullable: bool,
    description: Option<String>,
) -> SchemaNode {
    SchemaNode::Primitive {
        primitive,
        format,
        constraints,
        nullable,
        description,
    }
}

pub(super) fn synthesize_operation_id(method: &str, path: &str) -> String {
    let cleaned: String = path
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|seg| seg.trim_matches('{').trim_matches('}'))
        .collect::<Vec<_>>()
        .join("_");
    format!("{method}_{cleaned}")
}

fn convert_ref_or_schema(schema: &ReferenceOr<Schema>, hint_name: &str) -> Result<SchemaNode> {
    match schema {
        ReferenceOr::Reference { reference } => Ok(SchemaNode::Ref {
            name: ref_name(reference),
        }),
        ReferenceOr::Item(schema) => convert_schema(schema, hint_name),
    }
}

fn convert_ref_or_box_schema(
    schema: &ReferenceOr<Box<Schema>>,
    hint_name: &str,
) -> Result<SchemaNode> {
    match schema {
        ReferenceOr::Reference { reference } => Ok(SchemaNode::Ref {
            name: ref_name(reference),
        }),
        ReferenceOr::Item(schema) => convert_schema(schema, hint_name),
    }
}

fn convert_schema(schema: &Schema, hint_name: &str) -> Result<SchemaNode> {
    let nullable = schema.schema_data.nullable;
    let description = schema.schema_data.description.clone();

    match &schema.schema_kind {
        SchemaKind::Type(Type::String(string_type)) => {
            if !string_type.enumeration.is_empty() {
                let values = string_type
                    .enumeration
                    .iter()
                    .map(|maybe_string| match maybe_string {
                        Some(value) => EnumValue::String(value.clone()),
                        None => EnumValue::Null,
                    })
                    .collect();
                return Ok(normalize_enum_node(values, &schema.schema_data));
            }
            let constraints = Constraints {
                length: length_bounds(string_type.min_length, string_type.max_length),
                pattern: string_type.pattern.clone(),
                number: NumberBounds::default(),
            };
            Ok(primitive(
                PrimitiveKind::String,
                format_string(&string_type.format),
                constraints,
                nullable,
                description,
            ))
        }
        SchemaKind::Type(Type::Number(number_type)) => {
            if !number_type.enumeration.is_empty() {
                let values = number_type
                    .enumeration
                    .iter()
                    .map(|maybe_number| match maybe_number {
                        Some(number) => EnumValue::Number(*number),
                        None => EnumValue::Null,
                    })
                    .collect();
                return Ok(normalize_enum_node(values, &schema.schema_data));
            }
            let number = NumberBounds::from_flags(
                number_type.minimum,
                number_type.maximum,
                number_type.exclusive_minimum,
                number_type.exclusive_maximum,
            )
            .with_multiple_of(number_type.multiple_of);
            Ok(primitive(
                PrimitiveKind::Number,
                format_number(&number_type.format),
                Constraints {
                    number,
                    ..Constraints::default()
                },
                nullable,
                description,
            ))
        }
        SchemaKind::Type(Type::Integer(integer_type)) => {
            if !integer_type.enumeration.is_empty() {
                let values = integer_type
                    .enumeration
                    .iter()
                    .map(|maybe_integer| match maybe_integer {
                        Some(integer) => EnumValue::Number(*integer as f64),
                        None => EnumValue::Null,
                    })
                    .collect();
                return Ok(normalize_enum_node(values, &schema.schema_data));
            }
            let number = NumberBounds::from_flags(
                integer_type.minimum.map(|bound| bound as f64),
                integer_type.maximum.map(|bound| bound as f64),
                integer_type.exclusive_minimum,
                integer_type.exclusive_maximum,
            )
            .with_multiple_of(integer_type.multiple_of.map(|step| step as f64));
            Ok(primitive(
                PrimitiveKind::Integer,
                format_integer(&integer_type.format),
                Constraints {
                    number,
                    ..Constraints::default()
                },
                nullable,
                description,
            ))
        }
        SchemaKind::Type(Type::Boolean(boolean_type)) => {
            if !boolean_type.enumeration.is_empty() {
                let values = boolean_type
                    .enumeration
                    .iter()
                    .map(|maybe_bool| match maybe_bool {
                        Some(flag) => EnumValue::Bool(*flag),
                        None => EnumValue::Null,
                    })
                    .collect();
                return Ok(normalize_enum_node(values, &schema.schema_data));
            }
            Ok(primitive(
                PrimitiveKind::Boolean,
                None,
                Constraints::default(),
                nullable,
                description,
            ))
        }
        SchemaKind::Type(Type::Object(object_type)) => {
            convert_object(object_type, hint_name, nullable, description)
        }
        SchemaKind::Type(Type::Array(array_type)) => {
            let items = array_type
                .items
                .as_ref()
                .map(|item_schema| {
                    convert_ref_or_box_schema(item_schema, &format!("{hint_name}Item"))
                })
                .transpose()?
                .unwrap_or(SchemaNode::Unknown { description: None });
            Ok(SchemaNode::Array {
                items: Box::new(items),
                length: length_bounds(array_type.min_items, array_type.max_items),
                nullable,
                description,
            })
        }
        SchemaKind::AllOf { all_of } => {
            let items = all_of
                .iter()
                .enumerate()
                .map(|(i, v)| convert_ref_or_schema(v, &format!("{hint_name}AllOf{i}")))
                .collect::<Result<Vec<_>>>()?;
            if items.len() == 1 {
                return Ok(flatten_single_allof(items, nullable));
            }
            Ok(SchemaNode::AllOf { items, nullable })
        }
        SchemaKind::OneOf { one_of } => {
            let items = one_of
                .iter()
                .enumerate()
                .map(|(i, v)| convert_ref_or_schema(v, &format!("{hint_name}OneOf{i}")))
                .collect::<Result<Vec<_>>>()?;
            Ok(SchemaNode::OneOf {
                items,
                nullable,
                discriminator: schema
                    .schema_data
                    .discriminator
                    .as_ref()
                    .map(convert_discriminator),
            })
        }
        SchemaKind::AnyOf { any_of } => {
            let items = any_of
                .iter()
                .enumerate()
                .map(|(i, v)| convert_ref_or_schema(v, &format!("{hint_name}AnyOf{i}")))
                .collect::<Result<Vec<_>>>()?;
            Ok(SchemaNode::AnyOf {
                items,
                nullable,
                discriminator: schema
                    .schema_data
                    .discriminator
                    .as_ref()
                    .map(convert_discriminator),
            })
        }
        SchemaKind::Not { .. } => Ok(SchemaNode::Unknown { description }),
        SchemaKind::Any(any_schema) => convert_any_schema(
            any_schema,
            &schema.schema_data,
            hint_name,
            nullable,
            description,
        ),
    }
}

fn convert_any_schema(
    any_schema: &openapiv3::AnySchema,
    schema_data: &openapiv3::SchemaData,
    hint_name: &str,
    nullable: bool,
    description: Option<String>,
) -> Result<SchemaNode> {
    if any_schema.typ.as_deref() == Some("null") {
        return Ok(primitive(
            PrimitiveKind::Null,
            None,
            Constraints::default(),
            false,
            description,
        ));
    }
    if !any_schema.enumeration.is_empty() {
        let values = any_schema
            .enumeration
            .iter()
            .filter_map(enum_value)
            .collect();
        return Ok(normalize_enum_node(values, schema_data));
    }
    if !any_schema.all_of.is_empty() {
        let mut items = any_schema
            .all_of
            .iter()
            .enumerate()
            .map(|(index, schema)| {
                convert_ref_or_schema(schema, &format!("{hint_name}AllOf{index}"))
            })
            .collect::<Result<Vec<_>>>()?;
        if !any_schema.properties.is_empty() {
            items.push(shared_properties(any_schema, hint_name)?);
        }
        if items.len() == 1 {
            return Ok(flatten_single_allof(items, nullable));
        }
        return Ok(SchemaNode::AllOf { items, nullable });
    }
    let discriminator = schema_data
        .discriminator
        .as_ref()
        .map(convert_discriminator);
    let union = if !any_schema.one_of.is_empty() {
        let items = any_schema
            .one_of
            .iter()
            .enumerate()
            .map(|(index, schema)| {
                convert_ref_or_schema(schema, &format!("{hint_name}OneOf{index}"))
            })
            .collect::<Result<Vec<_>>>()?;
        Some(SchemaNode::OneOf {
            items,
            nullable: false,
            discriminator,
        })
    } else if !any_schema.any_of.is_empty() {
        let items = any_schema
            .any_of
            .iter()
            .enumerate()
            .map(|(index, schema)| {
                convert_ref_or_schema(schema, &format!("{hint_name}AnyOf{index}"))
            })
            .collect::<Result<Vec<_>>>()?;
        Some(SchemaNode::AnyOf {
            items,
            nullable: false,
            discriminator,
        })
    } else {
        None
    };
    if let Some(mut union) = union {
        if any_schema.properties.is_empty() {
            if nullable {
                set_root_nullable(&mut union);
            }
            return Ok(union);
        }
        return Ok(SchemaNode::AllOf {
            items: vec![union, shared_properties(any_schema, hint_name)?],
            nullable,
        });
    }

    let object_type = openapiv3::ObjectType {
        properties: any_schema.properties.clone(),
        required: any_schema.required.clone(),
        additional_properties: any_schema.additional_properties.clone(),
        min_properties: any_schema.min_properties,
        max_properties: any_schema.max_properties,
    };
    let mut object = convert_object(&object_type, hint_name, nullable, description)?;
    if let SchemaNode::Object {
        untyped, typeless, ..
    } = &mut object
    {
        *typeless = any_schema.typ.is_none() && any_schema.properties.is_empty();
        *untyped = *typeless
            && any_schema.required.is_empty()
            && any_schema.additional_properties.is_none();
    }
    Ok(object)
}

fn shared_properties(any_schema: &openapiv3::AnySchema, hint_name: &str) -> Result<SchemaNode> {
    let shared = openapiv3::ObjectType {
        properties: any_schema.properties.clone(),
        required: any_schema.required.clone(),
        additional_properties: None,
        min_properties: None,
        max_properties: None,
    };
    convert_object(&shared, hint_name, false, None)
}

fn convert_object(
    object_type: &openapiv3::ObjectType,
    hint_name: &str,
    nullable: bool,
    description: Option<String>,
) -> Result<SchemaNode> {
    let mut properties = IndexMap::new();
    let mut readonly_properties = Vec::new();
    let mut writeonly_properties = Vec::new();
    let mut const_properties = Vec::new();

    for (property_name, property_schema) in &object_type.properties {
        match property_schema {
            ReferenceOr::Item(schema) => {
                if schema.schema_data.read_only {
                    readonly_properties.push(property_name.clone());
                }
                if schema.schema_data.write_only {
                    writeonly_properties.push(property_name.clone());
                }
                if declares_const(&schema.schema_data) {
                    const_properties.push(property_name.clone());
                }
                properties.insert(
                    property_name.clone(),
                    convert_schema(schema, &format!("{hint_name}_{property_name}"))?,
                );
            }
            ReferenceOr::Reference { reference } => {
                properties.insert(
                    property_name.clone(),
                    SchemaNode::Ref {
                        name: ref_name(reference),
                    },
                );
            }
        }
    }

    let mut required = object_type.required.clone();
    for property_name in const_properties {
        if !required.iter().any(|name| name == &property_name) {
            required.push(property_name);
        }
    }

    let additional_properties = match &object_type.additional_properties {
        Some(AdditionalProperties::Any(false)) | None => None,
        Some(AdditionalProperties::Any(true)) => {
            Some(Box::new(SchemaNode::Unknown { description: None }))
        }
        Some(AdditionalProperties::Schema(schema)) => Some(Box::new(convert_ref_or_schema(
            schema,
            &format!("{hint_name}Additional"),
        )?)),
    };

    let additional_properties = if properties.is_empty() && additional_properties.is_none() {
        Some(Box::new(SchemaNode::Unknown { description: None }))
    } else {
        additional_properties
    };

    Ok(SchemaNode::Object {
        properties,
        required,
        readonly_properties,
        writeonly_properties,
        additional_properties,
        nullable,
        description,
        untyped: false,
        typeless: false,
    })
}

fn convert_discriminator(discriminator: &openapiv3::Discriminator) -> Discriminator {
    let mut mapping = IndexMap::new();
    for (discriminator_value, schema_ref) in &discriminator.mapping {
        mapping.insert(discriminator_value.clone(), ref_name(schema_ref));
    }
    Discriminator {
        property_name: discriminator.property_name.clone(),
        mapping,
    }
}

fn format_string(f: &VariantOrUnknownOrEmpty<StringFormat>) -> Option<String> {
    match f {
        VariantOrUnknownOrEmpty::Item(StringFormat::Date) => Some("date".into()),
        VariantOrUnknownOrEmpty::Item(StringFormat::DateTime) => Some("date-time".into()),
        VariantOrUnknownOrEmpty::Item(StringFormat::Password) => Some("password".into()),
        VariantOrUnknownOrEmpty::Item(StringFormat::Byte) => Some("byte".into()),
        VariantOrUnknownOrEmpty::Item(StringFormat::Binary) => Some("binary".into()),
        VariantOrUnknownOrEmpty::Unknown(s) => Some(s.clone()),
        VariantOrUnknownOrEmpty::Empty => None,
    }
}

fn format_number(f: &VariantOrUnknownOrEmpty<NumberFormat>) -> Option<String> {
    match f {
        VariantOrUnknownOrEmpty::Item(NumberFormat::Float) => Some("float".into()),
        VariantOrUnknownOrEmpty::Item(NumberFormat::Double) => Some("double".into()),
        VariantOrUnknownOrEmpty::Unknown(s) => Some(s.clone()),
        VariantOrUnknownOrEmpty::Empty => None,
    }
}

fn format_integer(f: &VariantOrUnknownOrEmpty<IntegerFormat>) -> Option<String> {
    match f {
        VariantOrUnknownOrEmpty::Item(IntegerFormat::Int32) => Some("int32".into()),
        VariantOrUnknownOrEmpty::Item(IntegerFormat::Int64) => Some("int64".into()),
        VariantOrUnknownOrEmpty::Unknown(s) => Some(s.clone()),
        VariantOrUnknownOrEmpty::Empty => None,
    }
}

fn enum_value(value: &Value) -> Option<EnumValue> {
    match value {
        Value::String(s) => Some(EnumValue::String(s.clone())),
        Value::Number(n) => n.as_f64().map(EnumValue::Number),
        Value::Bool(b) => Some(EnumValue::Bool(*b)),
        Value::Null => Some(EnumValue::Null),
        _ => None,
    }
}

fn declares_const(schema_data: &openapiv3::SchemaData) -> bool {
    schema_data
        .extensions
        .get("x-const")
        .and_then(Value::as_bool)
        == Some(true)
}

fn normalize_enum_node(values: Vec<EnumValue>, schema_data: &openapiv3::SchemaData) -> SchemaNode {
    let description = schema_data.description.clone();
    let mut saw_null = schema_data.nullable;
    let non_null: Vec<EnumValue> = values
        .into_iter()
        .filter(|v| {
            if matches!(v, EnumValue::Null) {
                saw_null = true;
                false
            } else {
                true
            }
        })
        .collect();

    if non_null.is_empty() {
        return primitive(
            PrimitiveKind::Null,
            None,
            Constraints::default(),
            false,
            description,
        );
    }

    SchemaNode::Enum {
        values: non_null,
        nullable: saw_null,
        description,
        is_const: declares_const(schema_data),
    }
}

fn flatten_single_allof(mut items: Vec<SchemaNode>, nullable: bool) -> SchemaNode {
    debug_assert_eq!(items.len(), 1);
    let mut item = items.pop().expect("single-member allOf");
    if nullable {
        set_root_nullable(&mut item);
    }
    item
}

fn set_root_nullable(schema: &mut SchemaNode) {
    match schema {
        SchemaNode::Ref { .. } | SchemaNode::Unknown { .. } => {
            *schema = SchemaNode::AllOf {
                items: vec![std::mem::replace(
                    schema,
                    SchemaNode::Unknown { description: None },
                )],
                nullable: true,
            };
        }
        SchemaNode::Object { nullable: flag, .. }
        | SchemaNode::Array { nullable: flag, .. }
        | SchemaNode::Enum { nullable: flag, .. }
        | SchemaNode::Primitive { nullable: flag, .. }
        | SchemaNode::AllOf { nullable: flag, .. }
        | SchemaNode::OneOf { nullable: flag, .. }
        | SchemaNode::AnyOf { nullable: flag, .. } => *flag = true,
    }
}

pub(super) fn ref_name(r: &str) -> String {
    r.rsplit('/').next().unwrap_or(r).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_operation_level_callback_ref_names_its_location() {
        let yaml = r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    post:
      responses: { "200": { description: ok } }
      callbacks:
        ev:
          $ref: '#/components/callbacks/Ev'
components:
  callbacks:
    Ev: {}
"#;
        let err = parse_openapi(yaml.as_bytes()).unwrap_err().to_string();
        assert!(err.contains(
            r#"callback $ref at operation level is not supported yet (at paths["/a"].post.callbacks.ev)"#
        ), "{err}");
    }
}
