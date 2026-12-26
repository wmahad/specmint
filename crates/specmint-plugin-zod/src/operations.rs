use specmint::adapter::{
    MediaType, OperationNode, ParameterLocation, ParameterNode, ParsedSpec, SchemaNode,
};
use specmint::naming::{Naming, Slot};
use specmint_plugin_ts::{
    BodyShape, OperationTypeNames, OperationTypes, TypeName, request_body_shape,
    response_body_shape,
};

use crate::{Twins, ZodOptions, request_twins};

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
    pub statuses: Vec<(String, StatusSchemas)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusSchemas {
    Any(String),
    ByContentType(Vec<(String, String)>),
}

impl ZodOptions {
    pub fn operation_schema_name(&self, type_name: &TypeName) -> String {
        self.affixed(&type_name.base, &type_name.dedupe)
    }

    fn body_schema_name(&self, twins: &Twins, type_name: &TypeName) -> String {
        type_name
            .reused_component()
            .and_then(|component| twins.get(component))
            .map(|twin| twin.name.clone())
            .unwrap_or_else(|| self.operation_schema_name(type_name))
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

fn status_shape<'a>(operation: &'a OperationNode, code: &str) -> Shape<'a> {
    match operation.status_content(code) {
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
    twins: &Twins,
) -> Vec<Entry<'a>> {
    let operation = types.operation();
    let mut entries = Vec::new();
    let mut param_names: Vec<(&'a ParameterNode, String)> = Vec::new();
    for parameter in &operation.parameters {
        let named = zod.own_name(
            naming,
            index,
            format!(
                "`{}` {} parameter schema",
                parameter.name,
                parameter.location.name()
            ),
            naming.parameter_type_base(
                &operation.operation_id,
                parameter.location,
                &parameter.name,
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
            if variant.reused_component().is_some() {
                continue;
            }
            entries.push(named.entry(Value::Schema(Shape::Response(shape))));
        }
        let named = zod.shared(type_name);
        status_names.push((code, named.name.clone()));
        if type_name.reused_component().is_some() {
            continue;
        }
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
    let error_codes: Vec<&str> = status_names
        .iter()
        .map(|(code, _)| *code)
        .filter(|code| !code.starts_with('2') && operation.status_content(code).is_some())
        .collect();
    let error_base = naming.error_type_base(&operation.operation_id);
    let component_is_the_error = matches!(
        error_codes.as_slice(),
        [code] if types.status_variants(code).next().is_none()
            && matches!(
                status_shape(operation, code),
                Shape::Response(BodyShape::Schema(SchemaNode::Ref { name }))
                    if zod.schema_name_for(naming, name) == zod.affixed(&error_base, "")
            )
    );
    let errors: Vec<String> = error_codes.into_iter().filter_map(status_name).collect();
    if !errors.is_empty() && !component_is_the_error {
        let named = zod.own_name(
            naming,
            index,
            "error response schema".to_string(),
            error_base,
        );
        entries.push(named.entry(union_or_alias(errors)));
    }
    if let Some(body) = types.body_name() {
        let default = operation.default_request_content();
        let mut default_variant = None;
        for (content_type, variant, shape) in types.body_variants() {
            let named = zod.shared(variant);
            if default.is_some_and(|content| content.content_type == content_type) {
                default_variant = Some(zod.body_schema_name(twins, variant));
            }
            if variant.reused_component().is_some() {
                continue;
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
        if body.reused_component().is_none() {
            entries.push(named.entry(value));
        }
    }
    for location in ParameterLocation::ALL {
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

fn essence(content_type: &str) -> String {
    MediaType::parse(content_type).essence().to_string()
}

pub fn operation_schema_names(
    naming: &Naming,
    spec: &ParsedSpec,
    zod: &ZodOptions,
    types: &OperationTypes<'_>,
) -> Vec<OperationSchemaNames> {
    let twins = request_twins(naming, spec, zod);
    types
        .iter()
        .map(|types| {
            let params = ParameterLocation::ALL
                .into_iter()
                .filter_map(|location| {
                    let group = types.params_name(location)?;
                    Some((location, zod.operation_schema_name(group)))
                })
                .collect();
            let body_variants = types
                .body_variants()
                .map(|(content_type, variant, _)| {
                    (essence(content_type), zod.body_schema_name(&twins, variant))
                })
                .collect();
            let statuses = types
                .status_names()
                .filter_map(|(code, type_name, _)| {
                    let whole = zod.operation_schema_name(type_name);
                    let operation = types.operation();
                    let contents = operation
                        .response_content
                        .get(code)
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    if contents.len() < 2 {
                        return Some((code.to_string(), StatusSchemas::Any(whole)));
                    }
                    let mut by_type: Vec<(String, String)> = types
                        .status_variants(code)
                        .map(|(content_type, variant, _)| {
                            (essence(content_type), zod.operation_schema_name(variant))
                        })
                        .collect();
                    if by_type.is_empty() {
                        by_type.extend(
                            operation
                                .status_content(code)
                                .map(|content| (essence(&content.content_type), whole)),
                        );
                    }
                    (!by_type.is_empty())
                        .then(|| (code.to_string(), StatusSchemas::ByContentType(by_type)))
                })
                .collect();
            OperationSchemaNames {
                params,
                body: types
                    .body_name()
                    .map(|body| zod.body_schema_name(&twins, body)),
                body_variants,
                statuses,
            }
        })
        .collect()
}
