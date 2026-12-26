use indexmap::IndexMap;

use super::model::*;
use super::validate::{SpecFindings, SpecNote, key, operation_location};
use crate::config::CaseStyle;
use crate::naming::to_case;

fn same_enum(left: &SchemaNode, right: &SchemaNode) -> bool {
    match (left, right) {
        (
            SchemaNode::Enum {
                values: a,
                nullable: x,
                ..
            },
            SchemaNode::Enum {
                values: b,
                nullable: y,
                ..
            },
        ) => a == b && x == y,
        _ => false,
    }
}

const ENUM_SUFFIX: &str = "Enum";

struct Lifter {
    location: String,
    notes: Vec<SpecNote>,
    taken: IndexMap<String, Option<SchemaNode>>,
    lifted: IndexMap<String, SchemaNode>,
}

impl Lifter {
    fn new(spec: &ParsedSpec) -> Self {
        Self {
            location: String::new(),
            notes: Vec::new(),
            taken: spec
                .schemas
                .keys()
                .map(|name| (name.clone(), None))
                .collect(),
            lifted: IndexMap::new(),
        }
    }

    fn name_for(&mut self, base: &str, schema: &SchemaNode) -> String {
        let base = format!("{}{ENUM_SUFFIX}", to_case(base, CaseStyle::PascalCase));
        let mut candidate = base.clone();
        let mut counter = 2;
        loop {
            match self.taken.get(&candidate) {
                None => {
                    self.taken.insert(candidate.clone(), Some(schema.clone()));
                    self.lifted.insert(candidate.clone(), schema.clone());
                    if candidate != base {
                        self.notes.push(SpecNote::new(
                            format!(
                                "`{base}` is already a schema with other values, so this enum is named `{candidate}`"
                            ),
                            self.location.clone(),
                        ));
                    }
                    return candidate;
                }
                Some(Some(existing)) if same_enum(existing, schema) => return candidate,
                Some(_) => {
                    candidate = format!("{base}{counter}");
                    counter += 1;
                }
            }
        }
    }

    fn lift(&mut self, schema: &mut SchemaNode, context: &str) {
        match schema {
            SchemaNode::Enum { values, .. } if values.len() > 1 => {
                let name = self.name_for(context, schema);
                *schema = SchemaNode::Ref { name };
            }
            SchemaNode::Object {
                properties,
                additional_properties,
                ..
            } => {
                for (property, value) in properties.iter_mut() {
                    self.lift(value, &format!("{context} {property}"));
                }
                if let Some(additional) = additional_properties {
                    self.lift(additional, context);
                }
            }
            SchemaNode::Array { items, .. } => self.lift(items, context),
            SchemaNode::AllOf { items, .. }
            | SchemaNode::OneOf { items, .. }
            | SchemaNode::AnyOf { items, .. } => {
                for item in items {
                    self.lift(item, context);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn lift_enums(spec: &mut ParsedSpec, findings: &mut SpecFindings) {
    let mut lifter = Lifter::new(spec);
    for (name, schema) in spec.schemas.iter_mut() {
        if !matches!(schema, SchemaNode::Enum { .. }) {
            lifter.location = key("components.schemas", name);
            lifter.lift(schema, name);
        }
    }
    for op in &mut spec.operations {
        let id = op.operation_id.clone();
        lifter.location = operation_location(&op.path, &op.method);
        for param in &mut op.parameters {
            lifter.lift(&mut param.schema, &format!("{id} {}", param.name));
        }
        let body = format!("{id} Request");
        if let Some(schema) = &mut op.request_body {
            lifter.lift(schema, &body);
        }
        for content in &mut op.request_content {
            if let Some(schema) = &mut content.schema {
                lifter.lift(schema, &body);
            }
        }
        for (status, schema) in op.responses.iter_mut() {
            lifter.lift(schema, &format!("{id} {status}"));
        }
        for (status, contents) in op.response_content.iter_mut() {
            for content in contents {
                if let Some(schema) = &mut content.schema {
                    lifter.lift(schema, &format!("{id} {status}"));
                }
            }
        }
        for (status, headers) in op.response_headers.iter_mut() {
            for header in headers {
                lifter.lift(
                    &mut header.schema,
                    &format!("{id} {status} {}", header.name),
                );
            }
        }
    }
    spec.schemas.extend(lifter.lifted);
    findings.notes.extend(lifter.notes);
}
