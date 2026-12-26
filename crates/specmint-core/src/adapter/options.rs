use indexmap::IndexMap;

use super::model::*;
use super::validate::{SpecNote, SpecProblem, operation_location};
use crate::config::{AdapterConfig, CaseStyle, EnumPlacement, PathParamsCasing, ServerSelection};
use crate::error::{Error, Result};
use crate::naming::to_case;

#[derive(Debug, Default)]
pub struct AdapterFindings {
    pub problems: Vec<SpecProblem>,
    pub notes: Vec<SpecNote>,
}

pub fn apply_adapter_options(
    mut spec: ParsedSpec,
    options: &AdapterConfig,
) -> Result<(ParsedSpec, AdapterFindings)> {
    let mut findings = AdapterFindings::default();
    if let Some(content_type) = &options.content_type {
        keep_content_type(&mut spec, content_type, &mut findings);
    }
    if let Some(PathParamsCasing::Camelcase) = options.path_params_casing {
        camel_case_path_params(&mut spec, &mut findings);
    }
    if options.enums == EnumPlacement::Root {
        lift_enums(&mut spec);
    }
    if let Some(server) = &options.server {
        spec.base_url = Some(resolve_server(&spec.servers, server)?);
    }
    Ok((spec, findings))
}

fn keep_content_type(spec: &mut ParsedSpec, content_type: &str, findings: &mut AdapterFindings) {
    let wanted = MediaType::parse(content_type);
    let matches = |content: &MediaContent| content.media_type() == wanted;
    for op in &mut spec.operations {
        let location = operation_location(&op.path, &op.method);
        if !op.request_content.is_empty() {
            op.request_content.retain(matches);
            if op.request_content.is_empty() {
                findings.notes.push(SpecNote::new(
                    format!(
                        "the request body has no `{}` content, so adapter.contentType leaves it out",
                        wanted.essence()
                    ),
                    format!("{location}.requestBody"),
                ));
            }
            op.request_body = op
                .default_request_content()
                .and_then(|content| content.schema.clone());
        }
        let statuses: Vec<String> = op.response_content.keys().cloned().collect();
        for status in statuses {
            let contents = op.response_content.get_mut(&status).expect("status listed");
            contents.retain(matches);
            let schema = contents.first().and_then(|content| content.schema.clone());
            if contents.is_empty() {
                op.response_content.shift_remove(&status);
                findings.notes.push(SpecNote::new(
                    format!(
                        "the response has no `{}` content, so adapter.contentType types its body as an empty schema",
                        wanted.essence()
                    ),
                    format!("{location}.responses[{status:?}]"),
                ));
            }
            let description = match op.responses.get(&status) {
                Some(SchemaNode::Unknown { description }) => description.clone(),
                _ => None,
            };
            op.responses.insert(
                status,
                schema.unwrap_or(SchemaNode::Unknown { description }),
            );
        }
    }
}

fn camel_case_path_params(spec: &mut ParsedSpec, findings: &mut AdapterFindings) {
    for op in &mut spec.operations {
        let renamed: Vec<(usize, String)> = op
            .parameters
            .iter()
            .enumerate()
            .filter(|(_, param)| param.location == ParameterLocation::Path)
            .map(|(index, param)| (index, to_case(&param.name, CaseStyle::CamelCase)))
            .filter(|(index, name)| *name != op.parameters[*index].name)
            .collect();
        for (index, name) in renamed {
            let taken = op.parameters.iter().enumerate().any(|(other, param)| {
                other != index && param.location == ParameterLocation::Path && param.name == name
            });
            let param = &mut op.parameters[index];
            if taken || name.is_empty() {
                findings.problems.push(SpecProblem::new(
                    format!(
                        "path parameter `{}` would be renamed to `{name}`, which another path parameter already uses; it keeps its name",
                        param.name
                    ),
                    operation_location(&op.path, &op.method),
                ));
                continue;
            }
            param.spec_name = Some(std::mem::replace(&mut param.name, name));
        }
    }
}

fn resolve_server(servers: &[ServerNode], selection: &ServerSelection) -> Result<String> {
    let server = servers.get(selection.index).ok_or_else(|| {
        Error::config(format!(
            "adapter.server.index: {} is out of range, the spec declares {} top-level server(s)",
            selection.index,
            servers.len()
        ))
    })?;
    let mut url = server.url.clone();
    for (name, value) in &selection.variables {
        let Some(variable) = server.variables.get(name) else {
            let declared: Vec<&str> = server.variables.keys().map(String::as_str).collect();
            return Err(Error::config(format!(
                "adapter.server.variables.{name}: server {} ({}) declares no such variable (declared: {})",
                selection.index,
                server.url,
                if declared.is_empty() {
                    "none".to_string()
                } else {
                    declared.join(", ")
                }
            )));
        };
        if !variable.allowed.is_empty() && !variable.allowed.contains(value) {
            return Err(Error::config(format!(
                "adapter.server.variables.{name}: {value:?} is not one of {}",
                variable.allowed.join(", ")
            )));
        }
    }
    for (name, variable) in &server.variables {
        let value = selection.variables.get(name).unwrap_or(&variable.default);
        url = url.replace(&format!("{{{name}}}"), value);
    }
    Ok(url)
}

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
    taken: IndexMap<String, Option<SchemaNode>>,
    lifted: IndexMap<String, SchemaNode>,
}

impl Lifter {
    fn new(spec: &ParsedSpec) -> Self {
        Self {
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

fn lift_enums(spec: &mut ParsedSpec) {
    let mut lifter = Lifter::new(spec);
    for (name, schema) in spec.schemas.iter_mut() {
        if !matches!(schema, SchemaNode::Enum { .. }) {
            lifter.lift(schema, name);
        }
    }
    for op in &mut spec.operations {
        let id = op.operation_id.clone();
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
}
