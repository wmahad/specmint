use super::lift::lift_enums;
use super::model::*;
use super::reuse::reuse_components;
use super::validate::{SpecFindings, SpecNote, SpecProblem, operation_location};
use crate::config::{CaseStyle, Config, EnumPlacement, PathParamsCasing, ServerSelection};
use crate::error::{Error, Result};
use crate::naming::{Naming, to_case};

pub fn apply_adapter_options(
    mut spec: ParsedSpec,
    config: &Config,
) -> Result<(ParsedSpec, SpecFindings)> {
    let options = &config.adapter;
    let mut findings = SpecFindings::default();
    if let Some(content_type) = &options.content_type {
        keep_content_type(&mut spec, content_type, &mut findings);
    }
    if let Some(PathParamsCasing::Camelcase) = options.path_params_casing {
        camel_case_path_params(&mut spec, &mut findings);
    }
    let naming =
        Naming::new(config.naming.clone())?.with_schemas(spec.schemas.keys().map(String::as_str));
    findings.notes.extend(reuse_components(&mut spec, &naming));
    if options.enums == EnumPlacement::Root {
        lift_enums(&mut spec, &mut findings);
    }
    if let Some(server) = &options.server {
        let url = resolve_server(&spec.servers, server)?;
        report_unfilled_variables(&url, server.index, &mut findings);
        spec.base_url = Some(url);
    }
    Ok((spec, findings))
}

fn keep_content_type(spec: &mut ParsedSpec, content_type: &str, findings: &mut SpecFindings) {
    let wanted = MediaType::parse(content_type);
    for op in &mut spec.operations {
        let location = operation_location(&op.path, &op.method);
        if !op.request_content.is_empty() {
            retain_content_type(&mut op.request_content, &wanted);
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
            retain_content_type(contents, &wanted);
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

fn retain_content_type(contents: &mut Vec<MediaContent>, wanted: &MediaType) {
    if contents
        .iter()
        .any(|content| content.media_type() == *wanted)
    {
        contents.retain(|content| content.media_type() == *wanted);
    } else {
        contents.retain(|content| content.media_type().covers(wanted));
    }
}

fn camel_case_path_params(spec: &mut ParsedSpec, findings: &mut SpecFindings) {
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
            let refusal = if name.is_empty() {
                Some(format!(
                    "path parameter `{}` would be renamed to an empty name; it keeps its name",
                    param.name
                ))
            } else if taken {
                Some(format!(
                    "path parameter `{}` would be renamed to `{name}`, which another path parameter already uses; it keeps its name",
                    param.name
                ))
            } else {
                None
            };
            if let Some(message) = refusal {
                findings.problems.push(SpecProblem::new(
                    message,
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
    Ok(without_default_port(&url))
}

fn report_unfilled_variables(url: &str, index: usize, findings: &mut SpecFindings) {
    let unfilled = url
        .split('{')
        .skip(1)
        .filter_map(|part| part.split_once('}').map(|(name, _)| name));
    for name in unfilled {
        findings.problems.push(SpecProblem::new(
            format!(
                "the server URL names `{{{name}}}`, which the server declares no variable for; it stays as written"
            ),
            format!("servers[{index}].url"),
        ));
    }
}

pub fn without_default_port(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let default = match scheme.to_ascii_lowercase().as_str() {
        "http" => 80,
        "https" => 443,
        _ => return url.to_string(),
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    match authority.rsplit_once(':') {
        Some((host, port))
            if port.bytes().all(|byte| byte.is_ascii_digit()) && port.parse() == Ok(default) =>
        {
            format!("{scheme}://{host}{tail}")
        }
        _ => url.to_string(),
    }
}
