use std::collections::HashSet;

use regex::{Regex, RegexBuilder};

use super::model::{OperationNode, ParsedSpec, SchemaMap, SchemaNode};
use crate::config::{Filter, FilterType};
use crate::error::{Error, Result};

#[derive(Debug, Default)]
pub struct SpecFilter {
    include: FilterSet,
    exclude: FilterSet,
}

#[derive(Debug, Default)]
struct FilterSet {
    operations: Vec<(OperationField, Regex)>,
    schema_names: Vec<Regex>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OperationField {
    Tag,
    OperationId,
    Path,
    Method,
    ContentType,
}

impl OperationField {
    fn of(filter_type: FilterType) -> Option<Self> {
        match filter_type {
            FilterType::Tag => Some(Self::Tag),
            FilterType::OperationId => Some(Self::OperationId),
            FilterType::Path => Some(Self::Path),
            FilterType::Method => Some(Self::Method),
            FilterType::ContentType => Some(Self::ContentType),
            FilterType::SchemaName => None,
        }
    }

    fn matches(self, op: &OperationNode, regex: &Regex) -> bool {
        let test = |value: &str| regex.is_match(value);
        match self {
            Self::Tag => op.tags.iter().any(|tag| test(tag)),
            Self::OperationId => test(&op.operation_id),
            Self::Path => test(&op.path),
            Self::Method => test(&op.method),
            Self::ContentType => op
                .request_content
                .iter()
                .any(|content| test(&content.content_type)),
        }
    }
}

impl FilterSet {
    fn new(option: &str, filters: &[Filter]) -> Result<Self> {
        let mut set = Self::default();
        for (index, filter) in filters.iter().enumerate() {
            let regex = RegexBuilder::new(&filter.pattern)
                .case_insensitive(filter.filter_type == FilterType::Method)
                .build()
                .map_err(|e| {
                    Error::config(format!(
                        "{option}[{index}].pattern: invalid regex {:?}: {e}",
                        filter.pattern
                    ))
                })?;
            match OperationField::of(filter.filter_type) {
                Some(field) => set.operations.push((field, regex)),
                None => set.schema_names.push(regex),
            }
        }
        Ok(set)
    }

    fn is_empty(&self) -> bool {
        self.operations.is_empty() && self.schema_names.is_empty()
    }

    fn matches_operation(&self, op: &OperationNode) -> bool {
        self.operations
            .iter()
            .any(|(field, regex)| field.matches(op, regex))
    }

    fn matches_schema(&self, name: &str) -> bool {
        self.schema_names.iter().any(|regex| regex.is_match(name))
    }
}

impl SpecFilter {
    pub fn new(include: &[Filter], exclude: &[Filter]) -> Result<Self> {
        Ok(Self {
            include: FilterSet::new("include", include)?,
            exclude: FilterSet::new("exclude", exclude)?,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty()
    }

    pub fn apply(&self, mut spec: ParsedSpec) -> ParsedSpec {
        if self.is_empty() {
            return spec;
        }
        spec.operations.retain(|op| self.keeps_operation(op));

        let mut roots: Vec<&str> = Vec::new();
        for op in &spec.operations {
            for schema in operation_schemas(op) {
                collect_refs(schema, &mut roots);
            }
        }
        if self.include.is_empty() {
            roots.extend(self.schemas_outside_excluded_reach(&spec.schemas));
        } else {
            roots.extend(self.included_schemas(&spec.schemas));
        }
        let kept: HashSet<String> = reachable(&spec.schemas, roots)
            .into_iter()
            .map(str::to_string)
            .collect();
        spec.schemas.retain(|name, _| kept.contains(name));
        spec
    }

    fn keeps_operation(&self, op: &OperationNode) -> bool {
        !self.exclude.matches_operation(op)
            && (self.include.is_empty() || self.include.matches_operation(op))
    }

    fn included_schemas<'a>(&self, schemas: &'a SchemaMap) -> Vec<&'a str> {
        schemas
            .keys()
            .map(String::as_str)
            .filter(|name| self.include.matches_schema(name) && !self.exclude.matches_schema(name))
            .collect()
    }

    fn schemas_outside_excluded_reach<'a>(&self, schemas: &'a SchemaMap) -> Vec<&'a str> {
        let excluded = schemas
            .keys()
            .map(String::as_str)
            .filter(|name| self.exclude.matches_schema(name))
            .collect();
        let excluded_and_what_they_reach = reachable(schemas, excluded);
        schemas
            .keys()
            .map(String::as_str)
            .filter(|name| !excluded_and_what_they_reach.contains(name))
            .collect()
    }
}

fn operation_schemas(op: &OperationNode) -> impl Iterator<Item = &SchemaNode> {
    op.parameters
        .iter()
        .map(|p| &p.schema)
        .chain(op.request_body.iter())
        .chain(op.responses.values())
        .chain(
            op.request_content
                .iter()
                .chain(op.response_content.values().flatten())
                .filter_map(|content| content.schema.as_ref()),
        )
        .chain(
            op.response_headers
                .values()
                .flatten()
                .map(|header| &header.schema),
        )
}

fn reachable<'a>(schemas: &'a SchemaMap, roots: Vec<&'a str>) -> HashSet<&'a str> {
    let mut seen = HashSet::new();
    let mut stack = roots;
    while let Some(name) = stack.pop() {
        let Some((name, schema)) = schemas.get_key_value(name) else {
            continue;
        };
        if seen.insert(name.as_str()) {
            collect_refs(schema, &mut stack);
        }
    }
    seen
}

fn collect_refs<'a>(schema: &'a SchemaNode, out: &mut Vec<&'a str>) {
    match schema {
        SchemaNode::Ref { name } => out.push(name),
        SchemaNode::Object {
            properties,
            additional_properties,
            ..
        } => {
            for property in properties.values() {
                collect_refs(property, out);
            }
            if let Some(additional) = additional_properties {
                collect_refs(additional, out);
            }
        }
        SchemaNode::Array { items, .. } => collect_refs(items, out),
        SchemaNode::OneOf {
            items,
            discriminator,
            ..
        } => {
            for item in items {
                collect_refs(item, out);
            }
            if let Some(discriminator) = discriminator {
                out.extend(discriminator.mapping.values().map(String::as_str));
            }
        }
        SchemaNode::AllOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
            for item in items {
                collect_refs(item, out);
            }
        }
        SchemaNode::Enum { .. } | SchemaNode::Primitive { .. } | SchemaNode::Unknown { .. } => {}
    }
}
