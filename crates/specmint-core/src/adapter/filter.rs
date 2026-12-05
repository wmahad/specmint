use std::collections::HashSet;

use regex::{Regex, RegexBuilder};

use super::model::{OperationNode, ParsedSpec, SchemaMap, SchemaNode};
use crate::config::{Filter, FilterKind};
use crate::error::{Error, Result};

#[derive(Debug, Default)]
pub struct SpecFilter {
    include: Vec<CompiledFilter>,
    exclude: Vec<CompiledFilter>,
}

#[derive(Debug)]
struct CompiledFilter {
    kind: FilterKind,
    regex: Regex,
}

impl CompiledFilter {
    fn new(option: &str, index: usize, filter: &Filter) -> Result<Self> {
        let regex = RegexBuilder::new(&filter.pattern)
            .case_insensitive(filter.kind == FilterKind::Method)
            .build()
            .map_err(|e| {
                Error::config(format!(
                    "{option}[{index}].pattern: invalid regex {:?}: {e}",
                    filter.pattern
                ))
            })?;
        Ok(Self {
            kind: filter.kind,
            regex,
        })
    }

    fn matches_operation(&self, op: &OperationNode) -> bool {
        let test = |value: &str| self.regex.is_match(value);
        match self.kind {
            FilterKind::Tag => op.tags.iter().any(|tag| test(tag)),
            FilterKind::OperationId => test(&op.operation_id),
            FilterKind::Path => test(&op.path),
            FilterKind::Method => test(&op.method),
            FilterKind::ContentType => op.request_content_types.iter().any(|ct| test(ct)),
            FilterKind::SchemaName => false,
        }
    }

    fn matches_schema(&self, name: &str) -> bool {
        self.kind == FilterKind::SchemaName && self.regex.is_match(name)
    }
}

impl SpecFilter {
    pub fn new(include: &[Filter], exclude: &[Filter]) -> Result<Self> {
        let compile = |option: &str, filters: &[Filter]| {
            filters
                .iter()
                .enumerate()
                .map(|(index, filter)| CompiledFilter::new(option, index, filter))
                .collect::<Result<Vec<_>>>()
        };
        Ok(Self {
            include: compile("include", include)?,
            exclude: compile("exclude", exclude)?,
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
            let excluded: Vec<&str> = spec
                .schemas
                .keys()
                .map(String::as_str)
                .filter(|name| self.excludes_schema(name))
                .collect();
            let shadowed = reachable(&spec.schemas, excluded);
            roots.extend(
                spec.schemas
                    .keys()
                    .map(String::as_str)
                    .filter(|name| !shadowed.contains(name)),
            );
        } else {
            roots.extend(spec.schemas.keys().map(String::as_str).filter(|name| {
                self.include.iter().any(|f| f.matches_schema(name)) && !self.excludes_schema(name)
            }));
        }
        let kept: HashSet<String> = reachable(&spec.schemas, roots)
            .into_iter()
            .map(str::to_string)
            .collect();
        spec.schemas.retain(|name, _| kept.contains(name));
        spec
    }

    fn keeps_operation(&self, op: &OperationNode) -> bool {
        if self.exclude.iter().any(|f| f.matches_operation(op)) {
            return false;
        }
        self.include.is_empty() || self.include.iter().any(|f| f.matches_operation(op))
    }

    fn excludes_schema(&self, name: &str) -> bool {
        self.exclude.iter().any(|f| f.matches_schema(name))
    }
}

fn operation_schemas(op: &OperationNode) -> impl Iterator<Item = &SchemaNode> {
    op.parameters
        .iter()
        .map(|p| &p.schema)
        .chain(op.request_body.iter())
        .chain(op.responses.values())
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
