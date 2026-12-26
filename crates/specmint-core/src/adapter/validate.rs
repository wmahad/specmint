use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use openapiv3::{OpenAPI, Operation, Parameter, PathItem, ReferenceOr};
use regex::Regex;
use serde_json::{Map, Value};

use crate::adapter::discriminator::{
    Inheritance, ancestors, blocks_tag, declares_property, fixed_values, is_object_like,
    property_kind, resolve, usable_value,
};
use crate::adapter::model::{EnumValue, ParsedSpec, PrimitiveKind, SchemaMap, SchemaNode};
use crate::adapter::parse::synthesize_operation_id;
use crate::config::Validation;
use crate::naming::{Naming, is_identifier_name};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecProblem {
    pub message: String,
    pub location: String,
}

impl SpecProblem {
    pub(crate) fn new(message: impl Into<String>, location: impl Into<String>) -> Self {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecNote {
    pub message: String,
    pub location: String,
}

impl SpecNote {
    pub(crate) fn new(message: impl Into<String>, location: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            location: location.into(),
        }
    }
}

impl fmt::Display for SpecNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (at {})", self.message, self.location)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpecFindings {
    pub problems: Vec<SpecProblem>,
    pub notes: Vec<SpecNote>,
    pub(crate) origins: Origins,
}

impl SpecFindings {
    pub(crate) fn merge(&mut self, other: SpecFindings) {
        self.problems.extend(other.problems);
        self.notes.extend(other.notes);
    }

    pub(crate) fn dedup(&mut self) {
        dedup(&mut self.problems);
        dedup(&mut self.notes);
    }
}

fn dedup<T: PartialEq>(items: &mut Vec<T>) {
    let mut kept = Vec::with_capacity(items.len());
    for item in items.drain(..) {
        if !kept.contains(&item) {
            kept.push(item);
        }
    }
    *items = kept;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Origins(BTreeMap<String, String>);

impl Origins {
    pub(crate) fn record(&mut self, converted: impl Into<String>, source: impl Into<String>) {
        self.0.insert(converted.into(), source.into());
    }

    pub(crate) fn source(&self, converted: &str) -> String {
        let ends = converted
            .char_indices()
            .rev()
            .filter(|(_, c)| matches!(c, '.' | '['))
            .map(|(end, _)| end);
        std::iter::once(converted.len())
            .chain(ends)
            .find_map(|end| {
                let source = self.0.get(&converted[..end])?;
                Some(format!("{source}{}", &converted[end..]))
            })
            .unwrap_or_else(|| converted.to_string())
    }

    pub(crate) fn locate_problems(&self, problems: &mut [SpecProblem]) {
        for problem in problems {
            problem.location = self.source(&problem.location);
        }
    }

    pub(crate) fn locate(&self, findings: &mut SpecFindings) {
        if self.0.is_empty() {
            return;
        }
        self.locate_problems(&mut findings.problems);
        for note in &mut findings.notes {
            note.location = self.source(&note.location);
        }
        findings.dedup();
    }
}

pub fn validate_openapi(spec: &OpenAPI, doc: &Value) -> SpecFindings {
    validate_located(spec, doc, &Origins::default())
}

pub(crate) fn validate_located(spec: &OpenAPI, doc: &Value, origins: &Origins) -> SpecFindings {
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

    check_duplicate_operation_ids(spec, &mut problems);
    check_path_parameters(spec, &mut problems);
    check_security_schemes(
        spec,
        &origins.source("components.securitySchemes"),
        &mut problems,
    );
    let mut findings = SpecFindings {
        problems,
        notes: unused_server_notes(spec),
        origins: Origins::default(),
    };
    origins.locate(&mut findings);
    check_refs(doc, &mut findings);
    findings
}

pub fn naming_findings(naming: &Naming, validate: Validation) -> SpecFindings {
    let mut findings = SpecFindings::default();
    for collision in naming.collisions() {
        let (message, location) = (collision.message(), collision.location());
        if validate == Validation::Off || collision.repeats_operation_id() {
            findings.notes.push(SpecNote::new(message, location));
        } else {
            findings.problems.push(SpecProblem::new(message, location));
        }
    }
    findings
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

pub(crate) fn key(base: &str, name: &str) -> String {
    let plain = is_identifier_name(name);
    if plain && base.is_empty() {
        name.to_string()
    } else if plain {
        format!("{base}.{name}")
    } else {
        format!("{base}[{name:?}]")
    }
}

pub(crate) fn index(base: &str, i: usize) -> String {
    format!("{base}[{i}]")
}

pub fn operation_location(path: &str, method: &str) -> String {
    key(&key("paths", path), method)
}

fn check_duplicate_operation_ids(spec: &OpenAPI, problems: &mut Vec<SpecProblem>) {
    let mut seen = BTreeSet::new();
    let mut reported: BTreeMap<String, usize> = BTreeMap::new();
    for (path, method, op) in spec.operations() {
        let location = operation_location(path, method);
        let (id, message, location) = match &op.operation_id {
            Some(id) => (
                id.clone(),
                format!("duplicate operationId `{id}`"),
                key(&location, "operationId"),
            ),
            None => {
                let id = synthesize_operation_id(method, path);
                let message = format!(
                    "duplicate operationId `{id}`, which this operation gets from its method and path because it declares none"
                );
                (id, message, location)
            }
        };
        if seen.insert(id.clone()) {
            continue;
        }
        match reported.get(&id) {
            Some(first) => problems[*first].message.push_str(&format!(
                ", also repeated by {} {path}",
                method.to_ascii_uppercase()
            )),
            None => {
                reported.insert(id, problems.len());
                problems.push(SpecProblem::new(message, location));
            }
        }
    }
}

fn check_security_schemes(spec: &OpenAPI, section: &str, problems: &mut Vec<SpecProblem>) {
    let declared = |name: &str| {
        spec.components
            .as_ref()
            .is_some_and(|components| components.security_schemes.contains_key(name))
    };
    let global = spec
        .security
        .iter()
        .map(|list| ("security".to_string(), list));
    let own = spec.operations().filter_map(|(path, method, op)| {
        let location = key(&operation_location(path, method), "security");
        op.security.as_ref().map(|list| (location, list))
    });
    for (location, requirements) in global.chain(own) {
        for (position, requirement) in requirements.iter().enumerate() {
            for name in requirement.keys().filter(|name| !declared(name)) {
                problems.push(SpecProblem::new(
                    format!(
                        "security requirement names the scheme `{name}`, which {section} does not declare"
                    ),
                    key(&index(&location, position), name),
                ));
            }
        }
    }
}

fn unused_server_notes(spec: &OpenAPI) -> Vec<SpecNote> {
    let mut lists = Vec::new();
    for (path, item_ref) in spec.paths.iter() {
        let Some(item) = item_ref.as_item() else {
            continue;
        };
        if item.iter().any(|(_, op)| op.servers.is_empty()) {
            lists.push((key("paths", path), &item.servers));
        }
        lists.extend(
            item.iter()
                .map(|(method, op)| (operation_location(path, method), &op.servers)),
        );
    }
    lists
        .into_iter()
        .filter(|(_, servers)| servers.len() > 1)
        .map(|(location, servers)| {
            SpecNote::new(
                format!(
                    "only the first of {} servers, `{}`, is used",
                    servers.len(),
                    servers[0].url
                ),
                key(&location, "servers"),
            )
        })
        .collect()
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

fn check_refs(doc: &Value, findings: &mut SpecFindings) {
    let mut refs = Vec::new();
    collect_refs(doc, String::new(), Scope::Node, &mut refs);
    for Found {
        reference,
        location,
        place,
    } in refs
    {
        let unresolved = |pointer: &str| {
            resolve_pointer(doc, pointer)
                .is_none()
                .then(|| pointer.strip_prefix('/').unwrap_or(pointer).to_string())
        };
        match (place, reference.strip_prefix('#')) {
            (Place::Data(kind), _) => findings.notes.push(SpecNote::new(
                format!("$ref `{reference}` inside {kind} is literal; OpenAPI doesn't follow it"),
                location,
            )),
            (Place::Reference, Some(pointer)) => {
                if let Some(shown) = unresolved(pointer) {
                    findings.problems.push(SpecProblem::new(
                        format!("unresolved $ref `{reference}` (no {shown})"),
                        location,
                    ));
                }
            }
            (Place::Reference, None) => findings.notes.push(SpecNote::new(
                format!(
                    "$ref `{reference}` points outside the document, which specmint doesn't read"
                ),
                location,
            )),
            (Place::Extension(name), Some(pointer)) => {
                if let Some(shown) = unresolved(pointer) {
                    findings.notes.push(SpecNote::new(
                        format!("unresolved $ref `{reference}` in extension `{name}` (no {shown})"),
                        location,
                    ));
                }
            }
            (Place::Extension(name), None) => findings.notes.push(SpecNote::new(
                format!(
                    "$ref `{reference}` in extension `{name}` points outside the document, which specmint doesn't read"
                ),
                location,
            )),
        }
    }
}

struct Found<'a> {
    reference: &'a str,
    location: String,
    place: Place<'a>,
}

#[derive(Clone, Copy)]
enum Place<'a> {
    Reference,
    Data(&'static str),
    Extension(&'a str),
}

#[derive(Clone, Copy)]
enum Scope<'a> {
    Node,
    NameMap(&'static str),
    Example,
    Data(&'static str),
    Extension(&'a str),
    ExtensionExamples(&'a str),
    ExtensionExample(&'a str),
}

const NAME_MAPS: [&str; 17] = [
    "properties",
    "patternProperties",
    "schemas",
    "responses",
    "parameters",
    "examples",
    "requestBodies",
    "headers",
    "securitySchemes",
    "links",
    "callbacks",
    "content",
    "paths",
    "encoding",
    "definitions",
    "$defs",
    "dependentSchemas",
];

fn collect_refs<'a>(value: &'a Value, loc: String, scope: Scope<'a>, out: &mut Vec<Found<'a>>) {
    match value {
        Value::Object(map) => {
            let place = match scope {
                Scope::NameMap(_) => None,
                Scope::Node | Scope::Example => Some(Place::Reference),
                Scope::Data(kind) => Some(Place::Data(kind)),
                Scope::Extension(name)
                | Scope::ExtensionExamples(name)
                | Scope::ExtensionExample(name) => Some(Place::Extension(name)),
            };
            if let (Some(place), Some(Value::String(reference))) = (place, map.get("$ref")) {
                out.push(Found {
                    reference,
                    location: loc.clone(),
                    place,
                });
            }
            for (name, child) in map {
                let child_scope = match scope {
                    Scope::Data(_) => scope,
                    Scope::Extension(ext) => match data_kind(name, child) {
                        Some(kind) => Scope::Data(kind),
                        None if name == "examples" && child.is_object() => {
                            Scope::ExtensionExamples(ext)
                        }
                        None => scope,
                    },
                    Scope::ExtensionExamples(ext) => Scope::ExtensionExample(ext),
                    Scope::ExtensionExample(_) if name == "value" => Scope::Data("example data"),
                    Scope::ExtensionExample(ext) => Scope::Extension(ext),
                    Scope::NameMap(kind) => {
                        if name.starts_with("x-") && matches!(kind, "paths" | "responses") {
                            Scope::Extension(name)
                        } else if kind == "examples" {
                            Scope::Example
                        } else {
                            Scope::Node
                        }
                    }
                    Scope::Example if name == "value" => Scope::Data("example data"),
                    Scope::Node | Scope::Example => {
                        if let Some(kind) = data_kind(name, child) {
                            Scope::Data(kind)
                        } else if name.starts_with("x-") {
                            Scope::Extension(name)
                        } else {
                            match NAME_MAPS.iter().find(|kind| **kind == name) {
                                Some(kind) if child.is_object() => Scope::NameMap(kind),
                                _ => Scope::Node,
                            }
                        }
                    }
                };
                collect_refs(child, key(&loc, name), child_scope, out);
            }
        }
        Value::Array(items) => {
            let item_scope = match scope {
                Scope::Data(_) | Scope::Extension(_) => scope,
                Scope::ExtensionExamples(ext) | Scope::ExtensionExample(ext) => {
                    Scope::Extension(ext)
                }
                Scope::Node | Scope::NameMap(_) | Scope::Example => Scope::Node,
            };
            for (i, child) in items.iter().enumerate() {
                collect_refs(child, index(&loc, i), item_scope, out);
            }
        }
        _ => {}
    }
}

fn data_kind(name: &str, child: &Value) -> Option<&'static str> {
    match name {
        "example" => Some("example data"),
        "examples" if child.is_array() => Some("example data"),
        "default" => Some("a default value"),
        "enum" => Some("an enum value"),
        "const" => Some("a const value"),
        _ => None,
    }
}

pub(crate) fn inheritance_findings(inheritance: &Inheritance) -> SpecFindings {
    let problems = inheritance
        .conflicts
        .iter()
        .map(|conflict| {
            let bases: Vec<String> = conflict
                .bases
                .iter()
                .map(|base| format!("`{base}`"))
                .collect();
            SpecProblem::new(
                format!(
                    "`{}` inherits the discriminator property `{}` from {}, which tag it with values no schema can satisfy together",
                    conflict.schema,
                    conflict.property,
                    bases.join(" and ")
                ),
                schema_location(&conflict.schema),
            )
        })
        .collect();
    let notes = inheritance
        .dropped
        .iter()
        .map(|dropped| {
            SpecNote::new(
                format!(
                    "`{}` also allows {} for `{}`, which its discriminator tag leaves out",
                    dropped.schema,
                    shown_values(&dropped.values),
                    dropped.property
                ),
                schema_location(&dropped.schema),
            )
        })
        .collect();
    SpecFindings {
        problems,
        notes,
        origins: Origins::default(),
    }
}

fn schema_location(name: &str) -> String {
    key(&key("components", "schemas"), name)
}

fn shown_values(values: &[EnumValue]) -> String {
    let shown: Vec<String> = values
        .iter()
        .map(|value| match value {
            EnumValue::String(text) => format!("`{text}`"),
            other => format!("`{}`", other.literal()),
        })
        .collect();
    shown.join(", ")
}

pub(crate) fn discriminator_findings(doc: &Value, spec: &ParsedSpec) -> SpecFindings {
    let mut findings = SpecFindings::default();
    visit_schema_nodes(doc, String::new(), None, &mut |map, loc| {
        check_discriminator(map, loc, spec, &mut findings);
    });
    dedup(&mut findings.problems);
    findings
}

pub(crate) fn nullable_item_findings(doc: &Value, swagger: bool) -> SpecFindings {
    let keyword = if swagger { "x-nullable" } else { "nullable" };
    let mut findings = SpecFindings::default();
    visit_schema_nodes(doc, String::new(), None, &mut |map, loc| {
        let Some(items) = map.get("items").and_then(Value::as_object) else {
            return;
        };
        if let Some(message) = nullable_items_message(items, keyword) {
            findings
                .notes
                .push(SpecNote::new(message, key(loc, "items")));
        }
    });
    findings
}

fn nullable_items_message(items: &Map<String, Value>, keyword: &str) -> Option<String> {
    let (cause, fix) = if is_reference(items) {
        return None;
    } else if declares_nullable(items) {
        (
            "are nullable".to_string(),
            format!("put `{keyword}: true` on the array instead of on its `items`"),
        )
    } else if lists_null_type(items) {
        (
            "list `\"null\"` in their `type`".to_string(),
            "move `\"null\"` from the items' `type` into the array's `type`".to_string(),
        )
    } else if lists_null_value(items) && !listed(items, "enum").iter().all(Value::is_null) {
        (
            "list `null` in their `enum`".to_string(),
            "make the array nullable instead".to_string(),
        )
    } else {
        let combiner = null_through(items)?;
        let members = if combiner == "allOf" { "every" } else { "a" };
        (
            format!("allow `null` through {members} `{combiner}` member"),
            "make the array nullable instead".to_string(),
        )
    };
    Some(format!(
        "array items {cause}, so the array can hold `null` entries; if the array itself can be null, {fix}"
    ))
}

fn is_reference(schema: &Map<String, Value>) -> bool {
    schema.get("$ref").is_some_and(Value::is_string)
}

fn declares_nullable(schema: &Map<String, Value>) -> bool {
    schema.get("nullable") == Some(&Value::Bool(true))
}

fn lists_null_type(schema: &Map<String, Value>) -> bool {
    listed(schema, "type").iter().any(|kind| kind == "null")
}

fn lists_null_value(schema: &Map<String, Value>) -> bool {
    listed(schema, "enum").iter().any(Value::is_null)
}

fn listed<'a>(schema: &'a Map<String, Value>, keyword: &str) -> &'a [Value] {
    schema
        .get(keyword)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn null_through(schema: &Map<String, Value>) -> Option<&'static str> {
    let all_of = listed(schema, "allOf");
    ["oneOf", "anyOf"]
        .into_iter()
        .find(|union| listed(schema, union).iter().any(allows_null))
        .or_else(|| (!all_of.is_empty() && all_of.iter().all(allows_null)).then_some("allOf"))
}

fn allows_null(member: &Value) -> bool {
    let Some(member) = member.as_object().filter(|member| !is_reference(member)) else {
        return false;
    };
    member.get("type").is_some_and(|kind| kind == "null")
        || member.get("const").is_some_and(Value::is_null)
        || declares_nullable(member)
        || lists_null_type(member)
        || lists_null_value(member)
        || null_through(member).is_some()
}

fn visit_schema_nodes<'a, F>(
    value: &'a Value,
    loc: String,
    names: Option<&'static str>,
    visit: &mut F,
) where
    F: FnMut(&'a Map<String, Value>, &str),
{
    match value {
        Value::Object(map) => {
            if names.is_none() {
                visit(map, &loc);
            }
            for (name, child) in map {
                let extension = name.starts_with("x-");
                let skipped = match names {
                    Some(kind) => extension && matches!(kind, "paths" | "responses"),
                    None => {
                        extension
                            || matches!(
                                name.as_str(),
                                "example" | "examples" | "default" | "enum" | "const"
                            )
                    }
                };
                if skipped {
                    continue;
                }
                let child_names = NAME_MAPS
                    .into_iter()
                    .find(|kind| names.is_none() && child.is_object() && kind == name);
                visit_schema_nodes(child, key(&loc, name), child_names, visit);
            }
        }
        Value::Array(items) => {
            for (i, child) in items.iter().enumerate() {
                visit_schema_nodes(child, index(&loc, i), None, visit);
            }
        }
        _ => {}
    }
}

fn check_discriminator(
    map: &Map<String, Value>,
    loc: &str,
    spec: &ParsedSpec,
    findings: &mut SpecFindings,
) {
    let Some(raw) = map.get("discriminator").and_then(Value::as_object) else {
        return;
    };
    let Some(property) = raw.get("propertyName").and_then(Value::as_str) else {
        return;
    };
    let schemas = &spec.schemas;
    let mapping: Vec<(&String, String)> = raw
        .get("mapping")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(value, target)| Some((value, ref_name(target.as_str()?))))
        .collect();
    let union = ["oneOf", "anyOf"]
        .into_iter()
        .find_map(|keyword| Some((keyword, map.get(keyword)?.as_array()?)));
    let base = schemas
        .keys()
        .find(|name| key(&key("components", "schemas"), name) == loc)
        .filter(|_| union.is_none());
    let mapping_loc = key(&key(loc, "discriminator"), "mapping");

    if let Some(base) = base
        && !declares_property(&SchemaNode::Ref { name: base.clone() }, property, schemas)
    {
        findings.problems.push(SpecProblem::new(
            format!("`{base}` does not declare its discriminator property `{property}`"),
            key(loc, "discriminator"),
        ));
    }

    for (value, target) in &mapping {
        let at = key(&mapping_loc, value);
        if !schemas.contains_key(target) {
            findings.problems.push(SpecProblem::new(
                format!(
                    "discriminator mapping `{value}` points at `{target}`, which is not a schema"
                ),
                at,
            ));
            continue;
        }
        if let Some((keyword, members)) = union
            && !members
                .iter()
                .any(|member| member_ref(member).as_ref() == Some(target))
        {
            findings.problems.push(SpecProblem::new(
                format!(
                    "discriminator mapping `{value}` points at `{target}`, which is not one of the {keyword} members"
                ),
                at,
            ));
            continue;
        }
        if let Some(base) = base
            && !ancestors(target, schemas)
                .iter()
                .any(|parent| parent == base)
        {
            findings.problems.push(SpecProblem::new(
                format!(
                    "discriminator mapping `{value}` points at `{target}`, which does not extend `{base}`"
                ),
                at,
            ));
            continue;
        }
        let member = SchemaNode::Ref {
            name: target.clone(),
        };
        let kind = property_kind(&member, property, schemas);
        let Some(tag) = usable_value(value, kind) else {
            findings.problems.push(SpecProblem::new(
                format!(
                    "discriminator mapping `{value}` cannot be a value of `{property}`, which is {}",
                    kind_name(kind)
                ),
                at,
            ));
            continue;
        };
        if let Some(fixed) = fixed_values(&member, property, schemas)
            && !fixed.contains(&tag)
        {
            findings.problems.push(SpecProblem::new(
                format!(
                    "discriminator value `{value}` maps to `{target}`, whose `{property}` allows only {}",
                    shown_values(&fixed)
                ),
                at,
            ));
        }
    }

    if let Some(base) = base {
        for name in schemas.keys() {
            if ancestors(name, schemas).iter().any(|parent| parent == base) {
                check_untagged_or_ambiguous(
                    name,
                    property,
                    &mapping,
                    schemas,
                    schema_location(name),
                    findings,
                );
            }
        }
    }

    let Some((keyword, members)) = union else {
        return;
    };
    for (i, member) in members.iter().enumerate() {
        let at = index(&key(loc, keyword), i);
        match member_ref(member) {
            Some(name) => {
                let Some(target) = resolve(&name, schemas) else {
                    continue;
                };
                let reference = SchemaNode::Ref { name: name.clone() };
                if !is_object_like(target, schemas) {
                    findings.problems.push(not_an_object(property, at));
                    continue;
                }
                if !declares_property(&reference, property, schemas) {
                    findings.notes.push(SpecNote::new(
                        format!(
                            "`{name}` does not declare the discriminator property `{property}`"
                        ),
                        at,
                    ));
                    continue;
                }
                check_left_out_values(&name, property, &mapping, schemas, &at, findings);
                check_untagged_or_ambiguous(&name, property, &mapping, schemas, at, findings);
            }
            None => {
                let declared_type = member.get("type").and_then(Value::as_str);
                if declared_type.is_some_and(|t| t != "object") {
                    findings.problems.push(not_an_object(property, at));
                } else if !declares_inline(member, property, schemas) {
                    findings.notes.push(SpecNote::new(
                        format!(
                            "an inline member does not declare the discriminator property `{property}`"
                        ),
                        at,
                    ));
                }
            }
        }
    }
}

fn check_left_out_values(
    name: &str,
    property: &str,
    mapping: &[(&String, String)],
    schemas: &SchemaMap,
    location: &str,
    findings: &mut SpecFindings,
) {
    let member = SchemaNode::Ref {
        name: name.to_string(),
    };
    let Some(fixed) = fixed_values(&member, property, schemas) else {
        return;
    };
    let kind = property_kind(&member, property, schemas);
    let listed: Vec<EnumValue> = mapping
        .iter()
        .filter(|(_, target)| target == name)
        .filter_map(|(value, _)| usable_value(value, kind))
        .collect();
    let left_out: Vec<EnumValue> = fixed
        .iter()
        .filter(|value| !listed.contains(value))
        .cloned()
        .collect();
    if left_out.len() < fixed.len() && !left_out.is_empty() {
        findings.notes.push(SpecNote::new(
            format!(
                "`{name}` also allows {} for `{property}`, which the mapping does not list for it; the union leaves it out",
                shown_values(&left_out)
            ),
            location,
        ));
    }
}

fn check_untagged_or_ambiguous(
    name: &str,
    property: &str,
    mapping: &[(&String, String)],
    schemas: &SchemaMap,
    location: String,
    findings: &mut SpecFindings,
) {
    let member = SchemaNode::Ref {
        name: name.to_string(),
    };
    let Some(target) = resolve(name, schemas).filter(|target| is_object_like(target, schemas))
    else {
        return;
    };
    let fixed = fixed_values(&member, property, schemas);
    if fixed.is_none() && blocks_tag(target, property, schemas) {
        let reason = if matches!(target, SchemaNode::OneOf { .. } | SchemaNode::AnyOf { .. }) {
            format!("is itself a union whose members do not all fix `{property}`")
        } else {
            format!("has variants of which only some fix `{property}`")
        };
        findings.notes.push(SpecNote::new(
            format!("`{name}` {reason}, so it stays untagged"),
            location,
        ));
        return;
    }
    if mapping.iter().any(|(_, target)| target == name) {
        return;
    }
    let kind = property_kind(&member, property, schemas);
    let Some(implicit) = usable_value(name, kind) else {
        if fixed.is_none() {
            findings.problems.push(SpecProblem::new(
                format!(
                    "`{name}` has no mapping entry and its schema name cannot be a value of `{property}`, which is {}; map a key it can use",
                    kind_name(kind)
                ),
                location,
            ));
        }
        return;
    };
    if fixed.is_some_and(|fixed| !fixed.contains(&implicit)) {
        return;
    }
    if let Some((value, other)) = mapping.iter().find(|(value, _)| value.as_str() == name) {
        findings.problems.push(SpecProblem::new(
            format!(
                "`{name}` is tagged with its schema name, but the mapping key `{value}` already points at `{other}`; the tag is ambiguous"
            ),
            location,
        ));
    }
}

fn declares_inline(member: &Value, property: &str, schemas: &SchemaMap) -> bool {
    if let Some(name) = member_ref(member) {
        return declares_property(&SchemaNode::Ref { name }, property, schemas);
    }
    member
        .get("properties")
        .and_then(Value::as_object)
        .is_some_and(|properties| properties.contains_key(property))
        || member
            .get("allOf")
            .and_then(Value::as_array)
            .is_some_and(|parts| {
                parts
                    .iter()
                    .any(|part| declares_inline(part, property, schemas))
            })
}

fn not_an_object(property: &str, location: String) -> SpecProblem {
    SpecProblem::new(
        format!(
            "a member that is not an object cannot carry the discriminator property `{property}`"
        ),
        location,
    )
}

fn member_ref(member: &Value) -> Option<String> {
    member.get("$ref").and_then(Value::as_str).map(ref_name)
}

fn ref_name(reference: &str) -> String {
    reference
        .rsplit('/')
        .next()
        .unwrap_or(reference)
        .trim()
        .to_string()
}

fn kind_name(kind: Option<PrimitiveKind>) -> &'static str {
    match kind {
        Some(PrimitiveKind::Integer) => "an integer",
        Some(PrimitiveKind::Number) => "a number",
        Some(PrimitiveKind::Boolean) => "a boolean",
        Some(PrimitiveKind::Null) => "null",
        Some(PrimitiveKind::String) | None => "a string",
    }
}

fn resolve_pointer<'a>(doc: &'a Value, pointer: &str) -> Option<&'a Value> {
    if pointer.is_empty() {
        return Some(doc);
    }
    pointer
        .strip_prefix('/')?
        .split('/')
        .try_fold(doc, |current, token| {
            let token = percent_decode(token)?.replace("~1", "/").replace("~0", "~");
            match current {
                Value::Object(map) => map.get(&token),
                Value::Array(items) => array_index(&token).and_then(|i| items.get(i)),
                _ => None,
            }
        })
}

fn array_index(token: &str) -> Option<usize> {
    let canonical = token == "0" || !token.starts_with('0');
    if canonical && token.bytes().all(|b| b.is_ascii_digit()) {
        token.parse().ok()
    } else {
        None
    }
}

fn percent_decode(token: &str) -> Option<String> {
    let bytes = token.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems(yaml: &str) -> Vec<SpecProblem> {
        let found = findings(yaml);
        assert_eq!(found.notes, []);
        found.problems
    }

    fn findings(yaml: &str) -> SpecFindings {
        validate_bytes(yaml.as_bytes())
    }

    fn validate_bytes(bytes: &[u8]) -> SpecFindings {
        crate::adapter::parse_and_validate(bytes, crate::config::Validation::Warn)
            .unwrap()
            .1
    }

    fn unresolved(reference: &str, location: &str) -> SpecProblem {
        let pointer = reference.strip_prefix("#/").unwrap();
        SpecProblem::new(
            format!("unresolved $ref `{reference}` (no {pointer})"),
            location,
        )
    }

    #[test]
    fn a_duplicate_operation_id_is_reported_at_the_second_operation() {
        let found = problems(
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
            found,
            [SpecProblem::new(
                "duplicate operationId `same`",
                r#"paths["/b"].get.operationId"#,
            )]
        );
    }

    #[test]
    fn a_path_template_without_a_path_parameter_is_reported_at_the_operation() {
        let found = problems(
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
            found,
            [SpecProblem::new(
                "path template `{petId}` has no matching path parameter",
                r#"paths["/pets/{petId}"].get"#,
            )]
        );
    }

    #[test]
    fn an_unresolved_schema_ref_is_reported_where_it_is_used() {
        let found = problems(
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
            found,
            [
                unresolved(
                    "#/components/schemas/Missing",
                    r#"paths["/pets"].get.responses["200"].content["application/json"].schema"#,
                ),
                unresolved(
                    "#/components/schemas/Missing",
                    "components.schemas.Owner.properties.pet",
                ),
            ]
        );
    }

    #[test]
    fn a_ref_to_a_missing_component_of_any_kind_is_reported() {
        let found = problems(
            r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets:
    $ref: '#/components/pathItems/Pets'
  /owners:
    get:
      operationId: listOwners
      parameters:
        - $ref: '#/components/parameters/Limit'
      requestBody:
        $ref: '#/components/requestBodies/Owner'
      responses:
        "200":
          $ref: '#/components/responses/Owners'
        default:
          description: error
          headers:
            X-Rate:
              $ref: '#/components/headers/Rate'
          links:
            next:
              $ref: '#/components/links/Next'
          content:
            application/json:
              schema:
                $ref: '#/components/schemas/Error'
              examples:
                broken:
                  $ref: '#/components/examples/Broken'
components:
  securitySchemes:
    Alias:
      $ref: '#/components/securitySchemes/Key'
  callbacks:
    Alias:
      $ref: '#/components/callbacks/Event'
"#,
        );
        assert_eq!(
            found,
            [
                unresolved("#/components/pathItems/Pets", r#"paths["/pets"]"#),
                unresolved(
                    "#/components/parameters/Limit",
                    r#"paths["/owners"].get.parameters[0]"#,
                ),
                unresolved(
                    "#/components/requestBodies/Owner",
                    r#"paths["/owners"].get.requestBody"#,
                ),
                unresolved(
                    "#/components/responses/Owners",
                    r#"paths["/owners"].get.responses["200"]"#,
                ),
                unresolved(
                    "#/components/headers/Rate",
                    r#"paths["/owners"].get.responses.default.headers["X-Rate"]"#,
                ),
                unresolved(
                    "#/components/links/Next",
                    r#"paths["/owners"].get.responses.default.links.next"#,
                ),
                unresolved(
                    "#/components/schemas/Error",
                    r#"paths["/owners"].get.responses.default.content["application/json"].schema"#,
                ),
                unresolved(
                    "#/components/examples/Broken",
                    r#"paths["/owners"].get.responses.default.content["application/json"].examples.broken"#,
                ),
                unresolved(
                    "#/components/securitySchemes/Key",
                    "components.securitySchemes.Alias",
                ),
                unresolved("#/components/callbacks/Event", "components.callbacks.Alias",),
            ]
        );
    }

    #[test]
    fn refs_to_components_of_every_kind_that_exist_are_not_reported() {
        let found = problems(
            r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /owners:
    get:
      operationId: listOwners
      parameters:
        - $ref: '#/components/parameters/Limit'
      requestBody:
        $ref: '#/components/requestBodies/Owner'
      responses:
        "200":
          $ref: '#/components/responses/Owners'
        default:
          description: error
          headers:
            X-Rate:
              $ref: '#/components/headers/Rate'
          links:
            next:
              $ref: '#/components/links/Next'
          content:
            application/json:
              schema:
                $ref: '#/components/schemas/Error'
              examples:
                fine:
                  $ref: '#/components/examples/Fine'
components:
  schemas:
    Error: { type: string }
  parameters:
    Limit: { name: limit, in: query, schema: { type: integer } }
  requestBodies:
    Owner: { content: { application/json: { schema: { type: string } } } }
  responses:
    Owners: { description: ok }
  headers:
    Rate: { schema: { type: integer } }
  links:
    Next: { operationId: listOwners }
  examples:
    Fine: { value: 1 }
  securitySchemes:
    Key: { type: apiKey, name: key, in: header }
    Alias: { $ref: '#/components/securitySchemes/Key' }
  callbacks:
    Event: {}
    Alias: { $ref: '#/components/callbacks/Event' }
"#,
        );
        assert_eq!(found, []);
    }

    #[test]
    fn a_deep_pointer_is_resolved_against_the_document() {
        let found = problems(
            r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets/{id}:
    get:
      operationId: getPet
      parameters:
        - { name: id, in: path, required: true, schema: { type: string } }
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema:
                type: object
                properties:
                  name: { $ref: '#/components/schemas/Pet/properties/name' }
                  age: { $ref: '#/components/schemas/Pet/properties/age' }
                  first: { $ref: '#/components/schemas/Pet/allOf/0' }
                  second: { $ref: '#/components/schemas/Pet/allOf/1' }
components:
  schemas:
    Pet:
      type: object
      allOf:
        - type: object
      properties:
        name: { type: string }
"#,
        );
        assert_eq!(
            found,
            [
                unresolved(
                    "#/components/schemas/Pet/properties/age",
                    r#"paths["/pets/{id}"].get.responses["200"].content["application/json"].schema.properties.age"#,
                ),
                unresolved(
                    "#/components/schemas/Pet/allOf/1",
                    r#"paths["/pets/{id}"].get.responses["200"].content["application/json"].schema.properties.second"#,
                ),
            ]
        );
    }

    #[test]
    fn escaped_pointer_tokens_are_unescaped_before_they_are_looked_up() {
        let found = problems(
            r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema:
                type: object
                properties:
                  slash: { $ref: '#/components/schemas/Odd/properties/a~1b' }
                  tilde: { $ref: '#/components/schemas/Odd/properties/a~0b' }
                  path: { $ref: '#/paths/~1pets/get/responses/200/description' }
                  wrong: { $ref: '#/components/schemas/Odd/properties/a~01b' }
components:
  schemas:
    Odd:
      type: object
      properties:
        a/b: { type: string }
        a~b: { type: string }
"#,
        );
        assert_eq!(
            found,
            [unresolved(
                "#/components/schemas/Odd/properties/a~01b",
                r#"paths["/pets"].get.responses["200"].content["application/json"].schema.properties.wrong"#,
            )]
        );
    }

    const HEAD: &str = r#"
openapi: 3.0.3
info: { title: t, version: "1" }
"#;

    fn literal(reference: &str, kind: &str, location: &str) -> SpecNote {
        SpecNote::new(
            format!("$ref `{reference}` inside {kind} is literal; OpenAPI doesn't follow it"),
            location,
        )
    }

    const AT: &str = r#"paths["/pets"].get.responses["200"].content["application/json"]"#;

    #[test]
    fn a_ref_inside_literal_data_is_a_note_whether_or_not_it_resolves() {
        let found = findings(&format!(
            r#"{HEAD}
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
                type: object
                example: {{ $ref: '#/nope' }}
                default: {{ $ref: '#/info' }}
                enum: [{{ nested: {{ $ref: '#/nope' }} }}]
                const: {{ $ref: '#/nope' }}
                examples: [{{ $ref: '#/info' }}]
              examples:
                sample:
                  value: {{ $ref: 'other.yaml#/Pet' }}
"#
        ));
        assert_eq!(found.problems, []);
        assert_eq!(
            found.notes,
            [
                literal("#/nope", "example data", &format!("{AT}.schema.example")),
                literal("#/info", "a default value", &format!("{AT}.schema.default")),
                literal(
                    "#/nope",
                    "an enum value",
                    &format!("{AT}.schema.enum[0].nested"),
                ),
                literal("#/nope", "a const value", &format!("{AT}.schema.const")),
                literal(
                    "#/info",
                    "example data",
                    &format!("{AT}.schema.examples[0]")
                ),
                literal(
                    "other.yaml#/Pet",
                    "example data",
                    &format!("{AT}.examples.sample.value"),
                ),
            ]
        );
    }

    #[test]
    fn an_unresolved_ref_inside_an_extension_is_a_note() {
        let found = findings(&format!(
            r#"{HEAD}
paths:
  x-paths: {{ $ref: '#/nope' }}
  /pets:
    get:
      operationId: list
      x-found: {{ $ref: '#/info' }}
      x-deep: {{ example: [{{ $ref: '#/components/schemas/Missing' }}] }}
      x-plain: {{ nested: [{{ $ref: '#/nope' }}] }}
      x-remote: {{ $ref: 'other.yaml#/Pet' }}
      responses:
        x-responses: {{ $ref: '#/nope' }}
        "200": {{ description: ok }}
"#
        ));
        assert_eq!(found.problems, []);
        assert_eq!(
            found.notes,
            [
                SpecNote::new(
                    "unresolved $ref `#/nope` in extension `x-paths` (no nope)",
                    r#"paths["x-paths"]"#,
                ),
                literal(
                    "#/components/schemas/Missing",
                    "example data",
                    r#"paths["/pets"].get["x-deep"].example[0]"#,
                ),
                SpecNote::new(
                    "unresolved $ref `#/nope` in extension `x-plain` (no nope)",
                    r#"paths["/pets"].get["x-plain"].nested[0]"#,
                ),
                SpecNote::new(
                    "$ref `other.yaml#/Pet` in extension `x-remote` points outside the document, which specmint doesn't read",
                    r#"paths["/pets"].get["x-remote"]"#,
                ),
                SpecNote::new(
                    "unresolved $ref `#/nope` in extension `x-responses` (no nope)",
                    r#"paths["/pets"].get.responses["x-responses"]"#,
                ),
            ]
        );
    }

    #[test]
    fn literal_data_nested_in_an_extension_is_a_note_whether_or_not_it_resolves() {
        let found = findings(&format!(
            r#"{HEAD}
paths: {{}}
x-foo:
  default: {{ $ref: '#/info' }}
  enum: [{{ $ref: '#/nope' }}]
  const: {{ $ref: '#/info' }}
  examples:
    sample:
      value: {{ $ref: '#/info' }}
      summary: {{ $ref: '#/nope' }}
    linked: {{ $ref: '#/info' }}
  deeper:
    example: {{ $ref: '#/info' }}
"#
        ));
        assert_eq!(found.problems, []);
        assert_eq!(
            found.notes,
            [
                literal("#/info", "a default value", r#"["x-foo"].default"#),
                literal("#/nope", "an enum value", r#"["x-foo"].enum[0]"#),
                literal("#/info", "a const value", r#"["x-foo"].const"#),
                literal(
                    "#/info",
                    "example data",
                    r#"["x-foo"].examples.sample.value"#,
                ),
                SpecNote::new(
                    "unresolved $ref `#/nope` in extension `x-foo` (no nope)",
                    r#"["x-foo"].examples.sample.summary"#,
                ),
                literal("#/info", "example data", r#"["x-foo"].deeper.example"#),
            ]
        );
    }

    #[test]
    fn schema_properties_named_example_and_default_are_schemas_not_data() {
        let found = findings(&format!(
            r#"{HEAD}
paths: {{}}
components:
  schemas:
    Odd:
      type: object
      properties:
        example: {{ $ref: '#/components/schemas/Missing' }}
        default: {{ $ref: '#/components/schemas/Odd' }}
"#
        ));
        assert_eq!(found.notes, []);
        assert_eq!(
            found.problems,
            [unresolved(
                "#/components/schemas/Missing",
                "components.schemas.Odd.properties.example",
            )]
        );
    }

    #[test]
    fn an_example_that_is_itself_a_ref_is_a_real_reference() {
        let found = findings(&format!(
            r#"{HEAD}
paths: {{}}
components:
  examples:
    Fine: {{ value: 1 }}
  schemas:
    S:
      type: object
      properties:
        a:
          type: string
          examples:
            broken: {{ $ref: '#/components/examples/Broken' }}
            fine: {{ $ref: '#/components/examples/Fine' }}
"#
        ));
        assert_eq!(found.notes, []);
        assert_eq!(
            found.problems,
            [unresolved(
                "#/components/examples/Broken",
                "components.schemas.S.properties.a.examples.broken",
            )]
        );
    }

    #[test]
    fn validation_off_reports_neither_problems_nor_notes() {
        let doc = format!(
            r#"{HEAD}
paths: {{}}
components:
  schemas:
    S:
      type: object
      example: {{ $ref: '#/nope' }}
      properties:
        a: {{ $ref: '#/nope' }}
        b: {{ $ref: 'other.yaml#/B' }}
"#
        );
        let (_, off) =
            crate::adapter::parse_and_validate(doc.as_bytes(), crate::config::Validation::Off)
                .unwrap();
        assert_eq!(off.notes, []);
        assert_eq!(off.problems, []);
        let (_, warn) =
            crate::adapter::parse_and_validate(doc.as_bytes(), crate::config::Validation::Warn)
                .unwrap();
        assert_eq!(warn.notes.len(), 2);
        assert_eq!(warn.problems.len(), 1);
    }

    #[test]
    fn each_ref_is_reported_once() {
        let found = findings(&format!(
            r#"{HEAD}
paths: {{}}
components:
  schemas:
    S:
      type: object
      example: {{ $ref: '#/nope' }}
      x-ext: {{ $ref: '#/nope' }}
      properties:
        a: {{ $ref: 'other.yaml#/A' }}
        b: {{ $ref: '#/nope' }}
"#
        ));
        assert_eq!(found.notes.len(), 3);
        assert_eq!(found.problems.len(), 1);
        let mut locations: Vec<_> = found
            .notes
            .iter()
            .map(|n| n.location.as_str())
            .chain(found.problems.iter().map(|p| p.location.as_str()))
            .collect();
        locations.sort();
        locations.dedup();
        assert_eq!(locations.len(), 4);
    }

    #[test]
    fn a_ref_to_another_document_is_a_note() {
        let found = findings(&format!(
            r#"{HEAD}
paths:
  /pets:
    get:
      operationId: list
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: {{ $ref: 'other.yaml#/components/schemas/Pet' }}
"#
        ));
        assert_eq!(found.problems, []);
        assert_eq!(
            found.notes,
            [SpecNote::new(
                "$ref `other.yaml#/components/schemas/Pet` points outside the document, which specmint doesn't read",
                format!("{AT}.schema"),
            )]
        );
    }

    #[test]
    fn schema_properties_named_like_keywords_are_still_checked() {
        let found = problems(&format!(
            r#"{HEAD}
paths: {{}}
components:
  schemas:
    Odd:
      type: object
      properties:
        $ref: {{ type: string }}
        default: {{ $ref: '#/components/schemas/Missing' }}
        value: {{ $ref: '#/components/schemas/Missing' }}
"#
        ));
        assert_eq!(
            found,
            [
                unresolved(
                    "#/components/schemas/Missing",
                    r#"components.schemas.Odd.properties.default"#,
                ),
                unresolved(
                    "#/components/schemas/Missing",
                    "components.schemas.Odd.properties.value",
                ),
            ]
        );
    }

    #[test]
    fn a_ref_to_a_target_a_rewrite_removes_resolves_against_the_original() {
        let found = problems(&format!(
            r#"{HEAD}
paths: {{}}
components:
  schemas:
    X:
      type: object
      properties:
        y: {{ const: fixed }}
    Z:
      type: object
      properties:
        copy: {{ $ref: '#/components/schemas/X/properties/y/const' }}
"#
        ));
        assert_eq!(found, []);
    }

    #[test]
    fn the_document_root_and_odd_pointer_tokens() {
        let found = problems(&format!(
            r#"{HEAD}
paths: {{}}
components:
  schemas:
    List:
      type: object
      allOf: [{{ type: string }}, {{ type: string }}]
      properties:
        root: {{ $ref: '#' }}
        leading: {{ $ref: '#/components/schemas/List/allOf/01' }}
        negative: {{ $ref: '#/components/schemas/List/allOf/-1' }}
        percent: {{ $ref: '#/components/schemas/List/allOf/%zz' }}
"#
        ));
        let at = |name: &str| format!("components.schemas.List.properties.{name}");
        assert_eq!(
            found,
            [
                unresolved("#/components/schemas/List/allOf/01", &at("leading")),
                unresolved("#/components/schemas/List/allOf/-1", &at("negative")),
                unresolved("#/components/schemas/List/allOf/%zz", &at("percent")),
            ]
        );
    }

    #[test]
    fn the_tiny_fixture_has_no_problems() {
        let bytes = std::fs::read("tests/fixtures/tiny.openapi.yaml").unwrap();
        assert_eq!(validate_bytes(&bytes), SpecFindings::default());
    }
}
