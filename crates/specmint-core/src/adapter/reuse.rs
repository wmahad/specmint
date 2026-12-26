use std::collections::{BTreeMap, HashMap};

use openapiv3::{ReferenceOr, Schema};
use serde_json::Value;

use super::model::*;
use super::parse::ref_name;
use super::validate::{SpecNote, operation_location};
use crate::cycles::resolve_ref_name;
use crate::naming::Naming;

const DOCS: [&str; 4] = ["description", "title", "summary", "externalDocs"];

type Components = indexmap::IndexMap<String, ReferenceOr<Schema>>;

#[derive(Default)]
pub(super) struct ComponentShapes(HashMap<String, Vec<String>>);

impl ComponentShapes {
    pub(super) fn new(components: &Components) -> Self {
        let mut shapes: HashMap<String, Vec<String>> = HashMap::new();
        for (name, schema) in components {
            let target = alias_end(name, components);
            let as_reference =
                matches!(schema, ReferenceOr::Reference { .. }).then(|| reference_shape(&target));
            let as_written = components
                .get(&target)
                .filter(|target| matches!(target, ReferenceOr::Item(_)))
                .and_then(|target| shape(target, components));
            for key in as_reference.into_iter().chain(as_written) {
                shapes.entry(key).or_default().push(name.clone());
            }
        }
        Self(shapes)
    }

    pub(super) fn identical_components(
        &self,
        schema: &ReferenceOr<Schema>,
        components: &Components,
    ) -> Vec<String> {
        shape(schema, components)
            .and_then(|key| self.0.get(&key).cloned())
            .unwrap_or_default()
    }
}

fn alias_end(name: &str, components: &Components) -> String {
    let mut current = name.to_string();
    for _ in 0..components.len() {
        let Some(ReferenceOr::Reference { reference }) = components.get(&current) else {
            break;
        };
        current = ref_name(reference);
    }
    current
}

fn reference_shape(name: &str) -> String {
    format!("$ref {name:?}")
}

fn shape(schema: &ReferenceOr<Schema>, components: &Components) -> Option<String> {
    match schema {
        ReferenceOr::Reference { reference } => Some(reference_shape(&alias_end(
            &ref_name(reference),
            components,
        ))),
        ReferenceOr::Item(schema) => {
            let value = serde_json::to_value(schema).ok()?;
            Some(schema_shape(&value, components))
        }
    }
}

fn schema_shape(schema: &Value, components: &Components) -> String {
    let Value::Object(fields) = schema else {
        return sorted(schema);
    };
    if let Some(reference) = fields.get("$ref").and_then(Value::as_str) {
        return reference_shape(&alias_end(&ref_name(reference), components));
    }
    let list = |value: &Value| match value {
        Value::Array(items) => {
            let items: Vec<String> = items
                .iter()
                .map(|item| schema_shape(item, components))
                .collect();
            format!("[{}]", items.join(","))
        }
        other => sorted(other),
    };
    let fields: BTreeMap<&str, String> = fields
        .iter()
        .filter(|(key, _)| !DOCS.contains(&key.as_str()))
        .map(|(key, value)| {
            let written = match (key.as_str(), value) {
                ("properties", Value::Object(properties)) => {
                    let properties: BTreeMap<&str, String> = properties
                        .iter()
                        .map(|(name, schema)| (name.as_str(), schema_shape(schema, components)))
                        .collect();
                    format!("{properties:?}")
                }
                ("items" | "additionalProperties" | "not", value) => {
                    schema_shape(value, components)
                }
                ("allOf" | "oneOf" | "anyOf", value) => list(value),
                ("required", Value::Array(names)) => {
                    let mut names: Vec<String> = names.iter().map(Value::to_string).collect();
                    names.sort();
                    names.join(",")
                }
                (_, value) => sorted(value),
            };
            (key.as_str(), written)
        })
        .collect();
    format!("{fields:?}")
}

fn sorted(value: &Value) -> String {
    match value {
        Value::Object(fields) => {
            let fields: BTreeMap<&str, String> = fields
                .iter()
                .map(|(key, value)| (key.as_str(), sorted(value)))
                .collect();
            format!("{fields:?}")
        }
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(sorted).collect();
            format!("[{}]", items.join(","))
        }
        other => other.to_string(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Request,
    Response,
}

fn declares_read_only(schema: &SchemaNode) -> bool {
    matches!(schema, SchemaNode::Object { readonly_properties, .. } if !readonly_properties.is_empty())
}

fn declares_write_only(schema: &SchemaNode) -> bool {
    matches!(schema, SchemaNode::Object { writeonly_properties, .. } if !writeonly_properties.is_empty())
}

fn can_stand_in(
    component: &str,
    inline: &SchemaNode,
    schemas: &SchemaMap,
    direction: Direction,
) -> bool {
    let resolve = |schema: &SchemaNode| match schema {
        SchemaNode::Ref { name } => schemas.get(resolve_ref_name(name, schemas)).cloned(),
        other => Some(other.clone()),
    };
    let Some(target) = schemas.get(component).and_then(resolve) else {
        return false;
    };
    if matches!(target, SchemaNode::Enum { .. })
        || resolve(inline).map(without_docs) != Some(without_docs(target.clone()))
    {
        return false;
    }
    match direction {
        Direction::Request => !target.reaches(schemas, &declares_read_only),
        Direction::Response => !target.any_node(&declares_write_only),
    }
}

fn without_docs(mut schema: SchemaNode) -> SchemaNode {
    strip_docs(&mut schema);
    schema
}

fn strip_docs(schema: &mut SchemaNode) {
    match schema {
        SchemaNode::Object {
            properties,
            required,
            readonly_properties,
            writeonly_properties,
            additional_properties,
            description,
            ..
        } => {
            *description = None;
            for names in [required, readonly_properties, writeonly_properties] {
                names.sort();
            }
            properties
                .values_mut()
                .chain(additional_properties.as_deref_mut())
                .for_each(strip_docs);
        }
        SchemaNode::Array {
            items, description, ..
        } => {
            *description = None;
            strip_docs(items);
        }
        SchemaNode::Enum { description, .. }
        | SchemaNode::Primitive { description, .. }
        | SchemaNode::Unknown { description } => *description = None,
        SchemaNode::AllOf { items, .. }
        | SchemaNode::OneOf { items, .. }
        | SchemaNode::AnyOf { items, .. } => items.iter_mut().for_each(strip_docs),
        SchemaNode::Ref { .. } => {}
    }
}

struct Reuser<'a> {
    schemas: &'a SchemaMap,
    owners: HashMap<String, &'a str>,
}

impl Reuser<'_> {
    fn component(
        &self,
        content: &MediaContent,
        names: &[String],
        direction: Direction,
    ) -> Option<String> {
        let schema = content.schema.as_ref()?;
        if !content.media_type().is_json() {
            return None;
        }
        names
            .iter()
            .filter_map(|name| self.owners.get(name))
            .find(|owner| {
                content
                    .identical_components
                    .iter()
                    .any(|same| same == *owner)
                    && !matches!(schema, SchemaNode::Ref { name } if name == *owner)
                    && can_stand_in(owner, schema, self.schemas, direction)
            })
            .map(|owner| owner.to_string())
    }
}

pub(super) fn reuse_components(spec: &mut ParsedSpec, naming: &Naming) -> Vec<SpecNote> {
    let reuser = Reuser {
        schemas: &spec.schemas,
        owners: spec
            .schemas
            .keys()
            .map(|name| (naming.schema_type_name(name), name.as_str()))
            .collect(),
    };
    let mut notes = Vec::new();
    for op in &mut spec.operations {
        let base = naming.operation_type_base(&op.operation_id);
        let location = operation_location(&op.path, &op.method);
        let mut note = |part: &str, component: &str| {
            notes.push(SpecNote::new(
                format!(
                    "the {part} of {} reuses {} (same schema)",
                    op.operation_id,
                    naming.schema_type_name(component)
                ),
                location.clone(),
            ));
        };

        let several = op.request_content.len() > 1;
        for content in &mut op.request_content {
            let name = if several {
                format!(
                    "{base}Body{}",
                    naming.content_type_name(&content.media_type())
                )
            } else {
                format!("{base}Body")
            };
            if let Some(component) = reuser.component(content, &[name], Direction::Request) {
                let part = if several {
                    format!("`{}` request body", content.content_type)
                } else {
                    "request body".to_string()
                };
                note(&part, &component);
                content.schema = Some(SchemaNode::Ref { name: component });
            }
        }
        if !op.request_content.is_empty() {
            op.request_body =
                default_content(&op.request_content).and_then(|content| content.schema.clone());
        }

        let success = op
            .responses
            .keys()
            .find(|code| code.starts_with('2'))
            .cloned();
        let mut errors = op.responses.keys().filter(|code| {
            !code.starts_with('2')
                && op
                    .response_content
                    .get(*code)
                    .is_some_and(|contents| contents.iter().any(|content| content.schema.is_some()))
        });
        let only_error = errors.next().cloned().filter(|_| errors.next().is_none());
        for (code, contents) in &mut op.response_content {
            let status = format!("{base}Status{}", naming.status_code_name(code));
            let several = contents.len() > 1;
            for content in contents {
                let names = if several {
                    vec![format!(
                        "{status}{}",
                        naming.content_type_name(&content.media_type())
                    )]
                } else {
                    let mut names = vec![status.clone()];
                    if success.as_ref() == Some(code) {
                        names.push(format!("{base}Response"));
                    }
                    if only_error.as_ref() == Some(code) {
                        names.push(format!("{base}Error"));
                    }
                    names
                };
                let Some(component) = reuser.component(content, &names, Direction::Response) else {
                    continue;
                };
                let part = if several {
                    format!("`{}` {code} response", content.content_type)
                } else {
                    format!("{code} response")
                };
                note(&part, &component);
                let reused = SchemaNode::Ref { name: component };
                if !several {
                    op.responses.insert(code.clone(), reused.clone());
                }
                content.schema = Some(reused);
            }
        }
    }
    notes
}
