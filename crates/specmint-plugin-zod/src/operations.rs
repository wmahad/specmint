use std::collections::HashSet;

use specmint::adapter::{
    MediaContent, MediaType, OperationNode, ParameterLocation, ParameterNode, SchemaMap, SchemaNode,
};
use specmint::config::CaseStyle;
use specmint::cycles::collect_refs;
use specmint::naming::{Naming, Slot, to_case};
use specmint_plugin_ts::{
    BodyShape, OperationTypeNames, OperationTypes, TypeName, request_body_shape,
    response_body_shape,
};

use crate::ZodOptions;

pub(crate) struct Entry<'a> {
    pub name: String,
    pub slot: Slot,
    pub type_name: String,
    pub value: Value<'a>,
}

pub(crate) enum Value<'a> {
    Schema(Shape<'a>),
    Alias(String),
    Union(Vec<String>),
    Object(Vec<(&'a str, String)>),
    Headers(&'a [ParameterNode]),
}

pub(crate) enum Shape<'a> {
    Plain(&'a SchemaNode, Option<&'a ParameterNode>),
    Response(BodyShape<'a>),
    Request(BodyShape<'a>),
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OperationSchemaNames {
    pub params: Vec<(ParameterLocation, String)>,
    pub body: Option<String>,
    pub body_variants: Vec<(String, String)>,
    pub statuses: Vec<(String, String)>,
}

const LOCATIONS: [(ParameterLocation, &str); 4] = [
    (ParameterLocation::Path, "Path"),
    (ParameterLocation::Query, "Query"),
    (ParameterLocation::Header, "Header"),
    (ParameterLocation::Cookie, "Cookie"),
];

fn location_word(location: ParameterLocation) -> &'static str {
    LOCATIONS
        .iter()
        .find(|(candidate, _)| *candidate == location)
        .map_or("", |(_, word)| word)
}

impl ZodOptions {
    pub fn operation_schema_name(&self, type_name: &TypeName) -> String {
        self.affixed(&type_name.base, &type_name.dedupe)
    }

    fn own_name(&self, naming: &Naming, index: usize, part: String, base: String) -> Named {
        let slot = Slot::operation(index, part);
        let dedupe = naming.dedupe(&slot);
        Named {
            name: self.affixed(&base, &dedupe),
            slot,
            type_name: format!("{base}{dedupe}"),
        }
    }

    fn shared(&self, type_name: &TypeName) -> Named {
        Named {
            name: self.operation_schema_name(type_name),
            slot: type_name.slot.clone(),
            type_name: type_name.name.clone(),
        }
    }
}

struct Named {
    name: String,
    slot: Slot,
    type_name: String,
}

impl Named {
    fn entry(self, value: Value<'_>) -> Entry<'_> {
        Entry {
            name: self.name,
            slot: self.slot,
            type_name: self.type_name,
            value,
        }
    }
}

fn status_content<'a>(operation: &'a OperationNode, code: &str) -> Option<&'a MediaContent> {
    let contents = operation.response_content.get(code)?;
    contents
        .iter()
        .find(|content| content.content_type == "application/json" && content.schema.is_some())
        .or_else(|| contents.iter().find(|content| content.schema.is_some()))
}

fn status_shape<'a>(operation: &'a OperationNode, code: &str) -> Shape<'a> {
    match status_content(operation, code) {
        Some(content) => Shape::Response(response_body_shape(
            &content.media_type(),
            content
                .schema
                .as_ref()
                .unwrap_or(&operation.responses[code]),
        )),
        None => Shape::Unknown,
    }
}

pub(crate) fn operation_entries<'a>(
    naming: &Naming,
    zod: &ZodOptions,
    index: usize,
    types: &OperationTypeNames<'a>,
) -> Vec<Entry<'a>> {
    let operation = types.operation();
    let base = naming.operation_type_base(&operation.operation_id);
    let mut entries = Vec::new();
    let mut param_names: Vec<(&'a ParameterNode, String)> = Vec::new();
    for parameter in &operation.parameters {
        let word = location_word(parameter.location);
        let named = zod.own_name(
            naming,
            index,
            format!(
                "`{}` {} parameter schema",
                parameter.name,
                word.to_ascii_lowercase()
            ),
            format!(
                "{base}{word}{}",
                to_case(&parameter.name, CaseStyle::PascalCase)
            ),
        );
        param_names.push((parameter, named.name.clone()));
        entries.push(named.entry(Value::Schema(Shape::Plain(
            &parameter.schema,
            Some(parameter),
        ))));
    }
    let mut status_names: Vec<(&'a str, String)> = Vec::new();
    for (code, type_name, _) in types.status_names() {
        let mut variants = Vec::new();
        for (_, variant, shape) in types.status_variants(code) {
            let named = zod.shared(variant);
            variants.push(named.name.clone());
            entries.push(named.entry(Value::Schema(Shape::Response(shape))));
        }
        let named = zod.shared(type_name);
        status_names.push((code, named.name.clone()));
        entries.push(named.entry(if variants.is_empty() {
            Value::Schema(status_shape(operation, code))
        } else {
            Value::Union(variants)
        }));
    }
    let mut header_names: Vec<(&str, String)> = Vec::new();
    for (code, _, _) in types.status_names() {
        let Some(headers) = types.response_headers_name(code) else {
            continue;
        };
        let named = zod.shared(headers.type_name);
        let value = match headers
            .alias_of
            .and_then(|first| header_names.iter().find(|(ts, _)| *ts == first))
        {
            Some((_, first)) => Value::Alias(first.clone()),
            None => Value::Headers(headers.headers),
        };
        header_names.push((&headers.type_name.name, named.name.clone()));
        entries.push(named.entry(value));
    }
    let status_name = |code: &str| {
        status_names
            .iter()
            .find(|(candidate, _)| *candidate == code)
            .map(|(_, name)| name.clone())
    };
    if let (Some(alias), Some(target)) = (
        types.success_alias_name(),
        types.success_status().and_then(status_name),
    ) {
        let named = zod.shared(alias);
        entries.push(named.entry(Value::Alias(target)));
    }
    let errors: Vec<String> = status_names
        .iter()
        .filter(|(code, _)| !code.starts_with('2') && status_content(operation, code).is_some())
        .map(|(_, name)| name.clone())
        .collect();
    if !errors.is_empty() {
        let named = zod.own_name(
            naming,
            index,
            "error response schema".to_string(),
            format!("{base}Error"),
        );
        entries.push(named.entry(union_or_alias(errors)));
    }
    if let Some(body) = types.body_name() {
        let default = operation.default_request_content();
        let mut default_variant = None;
        for (content_type, variant, shape) in types.body_variants() {
            let named = zod.shared(variant);
            if default.is_some_and(|content| content.content_type == content_type) {
                default_variant = Some(named.name.clone());
            }
            entries.push(named.entry(Value::Schema(Shape::Request(shape))));
        }
        let named = zod.shared(body);
        let value = match (default_variant, default) {
            (Some(variant), _) => Value::Alias(variant),
            (None, Some(content)) => Value::Schema(Shape::Request(request_body_shape(content))),
            (None, None) => match &operation.request_body {
                Some(schema) => Value::Schema(Shape::Request(BodyShape::Schema(schema))),
                None => Value::Schema(Shape::Unknown),
            },
        };
        entries.push(named.entry(value));
    }
    for (location, _) in LOCATIONS {
        let Some(group) = types.params_name(location) else {
            continue;
        };
        let named = zod.shared(group);
        let fields = param_names
            .iter()
            .filter(|(parameter, _)| parameter.location == location)
            .map(|(parameter, name)| (parameter.name.as_str(), name.clone()))
            .collect();
        entries.push(named.entry(Value::Object(fields)));
    }
    entries
}

fn union_or_alias(mut names: Vec<String>) -> Value<'static> {
    if names.len() == 1 {
        Value::Alias(names.remove(0))
    } else {
        Value::Union(names)
    }
}

pub fn operation_schema_names(
    zod: &ZodOptions,
    types: &OperationTypes<'_>,
) -> Vec<OperationSchemaNames> {
    types
        .iter()
        .map(|types| {
            let params = LOCATIONS
                .iter()
                .filter_map(|(location, _)| {
                    let group = types.params_name(*location)?;
                    Some((*location, zod.operation_schema_name(group)))
                })
                .collect();
            let body_variants = types
                .body_variants()
                .map(|(content_type, variant, _)| {
                    (
                        MediaType::parse(content_type).essence().to_string(),
                        zod.operation_schema_name(variant),
                    )
                })
                .collect();
            OperationSchemaNames {
                params,
                body: types
                    .body_name()
                    .map(|body| zod.operation_schema_name(body)),
                body_variants,
                statuses: types
                    .status_names()
                    .map(|(code, type_name, _)| {
                        (code.to_string(), zod.operation_schema_name(type_name))
                    })
                    .collect(),
            }
        })
        .collect()
}

pub(crate) fn without_read_only(schema: &SchemaNode, schemas: &SchemaMap) -> SchemaNode {
    fn strip<'s>(schema: &mut SchemaNode, schemas: &'s SchemaMap, open: &mut Vec<&'s str>) {
        match schema {
            SchemaNode::Ref { name } => {
                let Some((name, resolved)) = schemas.get_key_value(name.as_str()) else {
                    return;
                };
                if open.contains(&name.as_str()) || !reaches_read_only(name, schemas) {
                    return;
                }
                *schema = resolved.clone();
                open.push(name);
                strip(schema, schemas, open);
                open.pop();
            }
            SchemaNode::Object {
                properties,
                required,
                readonly_properties,
                additional_properties,
                ..
            } => {
                properties.retain(|name, _| !readonly_properties.contains(name));
                required.retain(|name| !readonly_properties.contains(name));
                readonly_properties.clear();
                properties
                    .values_mut()
                    .chain(additional_properties.as_deref_mut())
                    .for_each(|child| strip(child, schemas, open));
            }
            SchemaNode::Array { items, .. } => strip(items, schemas, open),
            SchemaNode::AllOf { items, .. }
            | SchemaNode::OneOf { items, .. }
            | SchemaNode::AnyOf { items, .. } => items
                .iter_mut()
                .for_each(|child| strip(child, schemas, open)),
            _ => {}
        }
    }
    let mut stripped = schema.clone();
    strip(&mut stripped, schemas, &mut Vec::new());
    stripped
}

fn reaches_read_only(name: &str, schemas: &SchemaMap) -> bool {
    let mut seen: HashSet<String> = HashSet::new();
    let mut pending = vec![name.to_string()];
    while let Some(name) = pending.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some(schema) = schemas.get(&name) else {
            continue;
        };
        if has_read_only(schema) {
            return true;
        }
        pending.extend(collect_refs(schema));
    }
    false
}

fn has_read_only(schema: &SchemaNode) -> bool {
    match schema {
        SchemaNode::Object {
            properties,
            readonly_properties,
            additional_properties,
            ..
        } => {
            !readonly_properties.is_empty()
                || properties
                    .values()
                    .chain(additional_properties.as_deref())
                    .any(has_read_only)
        }
        SchemaNode::Array { items, .. } => has_read_only(items),
        SchemaNode::AllOf { items, .. }
        | SchemaNode::OneOf { items, .. }
        | SchemaNode::AnyOf { items, .. } => items.iter().any(has_read_only),
        _ => false,
    }
}
