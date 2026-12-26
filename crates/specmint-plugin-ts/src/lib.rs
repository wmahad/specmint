use std::cell::Cell;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};

use schemars::JsonSchema;
use serde::Deserialize;
use specmint::adapter::{
    Discriminator, EnumValue, MediaContent, MediaType, MemberTag, OperationNode, ParameterLocation,
    ParameterNode, ParsedSpec, PrimitiveKind, SchemaMap, SchemaNode, declared_property,
};

use specmint::config::{
    CaseStyle, Config, OutputConfig, OverrideKind, OverrideMatch, PluginOutput,
};
use specmint::cycles::{build_ref_graph, find_circular_names};
use specmint::error::Result;
use specmint::naming::{
    Declaration, Naming, Override, OverrideSet, Scope, Slot, property_key, quote, to_case,
};
use specmint::plugin::{OutputFile, Plugin, PluginContext};

pub struct TsPlugin;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TsOptions {
    #[serde(default = "default_output")]
    pub output: PluginOutput,
    #[serde(rename = "enum", default)]
    pub enum_options: EnumOptions,
    #[serde(default)]
    pub syntax_type: ObjectSyntax,
    #[serde(default = "default_true")]
    pub strip_readonly: bool,
    #[serde(default = "default_true")]
    pub compact: bool,
    #[serde(default)]
    pub overrides: Vec<TsOverride>,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EnumOptions {
    #[serde(rename = "type", default = "default_enum_style")]
    pub style: EnumStyle,
}

impl Default for EnumOptions {
    fn default() -> Self {
        Self {
            style: default_enum_style(),
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EnumOverride {
    #[serde(rename = "type", default)]
    pub style: Option<EnumStyle>,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum EnumStyle {
    Enum,
    Literal,
    AsConst,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum ObjectSyntax {
    #[default]
    Type,
    Interface,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TsOverride {
    #[serde(rename = "match")]
    pub target: OverrideMatch,
    #[serde(rename = "enum", default)]
    pub enum_options: Option<EnumOverride>,
    #[serde(default)]
    pub syntax_type: Option<ObjectSyntax>,
}

impl Override for TsOverride {
    fn target(&self) -> &OverrideMatch {
        &self.target
    }
}

#[derive(Debug)]
pub struct TypeStyles {
    enum_style: EnumStyle,
    syntax: ObjectSyntax,
    overrides: OverrideSet<TsOverride>,
}

impl TypeStyles {
    pub fn enum_style(&self, schema_name: &str) -> EnumStyle {
        self.overrides
            .matching(OverrideKind::SchemaName, schema_name)
            .find_map(|ovr| ovr.enum_options.and_then(|e| e.style))
            .unwrap_or(self.enum_style)
    }

    pub fn syntax(&self, schema_name: &str) -> ObjectSyntax {
        self.overrides
            .matching(OverrideKind::SchemaName, schema_name)
            .find_map(|ovr| ovr.syntax_type)
            .unwrap_or(self.syntax)
    }

    pub fn enum_shape(&self, schema_name: &str, schema: &SchemaNode) -> Option<EnumShape> {
        self.enum_decision(schema_name, schema)
            .map(|decision| decision.shape)
    }

    pub fn enum_decision(&self, schema_name: &str, schema: &SchemaNode) -> Option<EnumDecision> {
        let SchemaNode::Enum {
            is_const, values, ..
        } = schema
        else {
            return None;
        };
        let wanted = self.enum_style(schema_name);
        let fell_back = wanted == EnumStyle::Enum && !fits_ts_enum(values);
        let style = if fell_back {
            EnumStyle::AsConst
        } else {
            wanted
        };
        let shape = match style {
            EnumStyle::Enum => EnumShape::TsEnum,
            EnumStyle::AsConst if !is_const => EnumShape::AsConstObject,
            EnumStyle::AsConst | EnumStyle::Literal => EnumShape::LiteralType,
        };
        Some(EnumDecision { shape, fell_back })
    }

    pub fn inline_enum_shape(&self, values: &[EnumValue]) -> EnumShape {
        self.inline_enum_decision(values).shape
    }

    pub fn inline_enum_decision(&self, values: &[EnumValue]) -> EnumDecision {
        let fits = fits_ts_enum(values);
        match self.enum_style {
            EnumStyle::Enum | EnumStyle::Literal if fits => EnumDecision {
                shape: EnumShape::TsEnum,
                fell_back: false,
            },
            EnumStyle::Enum | EnumStyle::Literal => EnumDecision {
                shape: EnumShape::AsConstObject,
                fell_back: true,
            },
            EnumStyle::AsConst => EnumDecision {
                shape: EnumShape::AsConstObject,
                fell_back: false,
            },
        }
    }

    fn enum_fallbacks(&self, spec: &ParsedSpec, naming: &Naming) -> Vec<EnumFallback> {
        let mut fallbacks = Vec::new();
        for (name, schema) in &spec.schemas {
            if let Some(decision) = self.enum_decision(name, schema)
                && decision.fell_back
            {
                fallbacks.push(EnumFallback {
                    subject: EnumSubject::Schema(name.clone()),
                    shape: decision.shape,
                });
            }
        }
        for op_names in OperationTypes::new(naming, spec).iter() {
            for (subject, values) in op_names.inline_enums() {
                let decision = self.inline_enum_decision(&values);
                if decision.fell_back {
                    fallbacks.push(EnumFallback {
                        subject,
                        shape: decision.shape,
                    });
                }
            }
        }
        fallbacks
    }
}

fn fits_ts_enum(values: &[EnumValue]) -> bool {
    values
        .iter()
        .all(|value| matches!(value, EnumValue::String(_) | EnumValue::Number(_)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnumDecision {
    pub shape: EnumShape,
    pub fell_back: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnumSubject {
    Schema(String),
    Parameter {
        operation: String,
        parameter: String,
    },
    ErrorCode {
        operation: String,
        status: String,
    },
}

impl std::fmt::Display for EnumSubject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Schema(name) => write!(f, "schema `{name}`"),
            Self::Parameter {
                operation,
                parameter,
            } => write!(
                f,
                "inline enum on operation `{operation}` parameter `{parameter}`"
            ),
            Self::ErrorCode { operation, status } => write!(
                f,
                "inline enum on operation `{operation}` error code of status `{status}`"
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumFallback {
    pub subject: EnumSubject,
    pub shape: EnumShape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnumShape {
    TsEnum,
    AsConstObject,
    LiteralType,
}

const AS_CONST_TYPE_SUFFIX: &str = "Key";

#[derive(Clone, Copy)]
struct Expanding<'a> {
    name: &'a str,
    outer: Option<&'a Expanding<'a>>,
}

const GLOBALS_IN_TYPES: [&str; 2] = ["Blob", "Record"];

#[derive(Clone)]
pub struct SchemaTypeNames<'a> {
    pub naming: &'a Naming,
    styles: &'a TypeStyles,
    schemas: &'a IndexMap<String, SchemaNode>,
    ref_renderer: Option<&'a dyn Fn(&str) -> String>,
    binary_as_blob: bool,
    expanding: Option<&'a Expanding<'a>>,
    widened: Rc<Cell<bool>>,
}

impl<'a> SchemaTypeNames<'a> {
    pub fn new(
        naming: &'a Naming,
        styles: &'a TypeStyles,
        schemas: &'a IndexMap<String, SchemaNode>,
    ) -> Self {
        Self {
            naming,
            styles,
            schemas,
            ref_renderer: None,
            binary_as_blob: false,
            expanding: None,
            widened: Rc::default(),
        }
    }

    fn is_expanding(&self, name: &str) -> bool {
        let mut frame = self.expanding;
        while let Some(current) = frame {
            if current.name == name {
                return true;
            }
            frame = current.outer;
        }
        false
    }

    pub fn with_binary_as_blob(&self) -> Self {
        Self {
            binary_as_blob: true,
            ..self.clone()
        }
    }

    pub fn binary_as_blob(&self) -> bool {
        self.binary_as_blob
    }

    pub fn with_ref_renderer(mut self, renderer: &'a dyn Fn(&str) -> String) -> Self {
        self.ref_renderer = Some(renderer);
        self
    }

    pub fn type_expression(&self, schema: &SchemaNode) -> Result<String> {
        schema_to_ts(schema, self, false)
    }

    fn render_ref(&self, schema_name: &str) -> String {
        match self.ref_renderer {
            Some(renderer) => renderer(schema_name),
            None => self.reference_type_name(schema_name),
        }
    }

    pub fn enum_shape(&self, schema_name: &str) -> Option<EnumShape> {
        let schema = self.schemas.get(schema_name)?;
        self.styles.enum_shape(schema_name, schema)
    }

    pub fn reference_type_name(&self, schema_name: &str) -> String {
        let declared = self.naming.schema_type_name(schema_name);
        if self.enum_shape(schema_name) == Some(EnumShape::AsConstObject) {
            as_const_key_type_name(&declared)
        } else {
            declared
        }
    }

    pub fn tag_member(&self, member: &SchemaNode, property: &str, value: &EnumValue) -> TagType {
        match declared_property(member, property, self.schemas) {
            Some(SchemaNode::Ref { name }) if self.enum_shape(name) == Some(EnumShape::TsEnum) => {
                self.enum_member_type(name, value)
                    .map(TagType::EnumMember)
                    .unwrap_or_else(|| TagType::Literal(value.literal()))
            }
            _ => TagType::Literal(value.literal()),
        }
    }

    pub fn tag_type(&self, member: &SchemaNode, property: &str, values: &[EnumValue]) -> String {
        if values.is_empty() {
            return "never".into();
        }
        values
            .iter()
            .map(|value| self.tag_member(member, property, value).into_text())
            .collect::<Vec<_>>()
            .join(" | ")
    }

    fn enum_member_type(&self, schema_name: &str, value: &EnumValue) -> Option<String> {
        let SchemaNode::Enum { values, .. } = self.schemas.get(schema_name)? else {
            return None;
        };
        let position = values.iter().position(|candidate| candidate == value)?;
        let type_name = self.naming.schema_type_name(schema_name);
        let member = self
            .naming
            .enum_members(schema_name, &type_name, values)
            .swap_remove(position);
        Some(if member.starts_with('\'') {
            format!("{type_name}[{member}]")
        } else {
            format!("{type_name}.{member}")
        })
    }

    pub fn reference_adds_null(&self, schema_name: &str) -> bool {
        self.ref_renderer.is_none()
            && matches!(
                self.enum_shape(schema_name),
                Some(EnumShape::TsEnum | EnumShape::AsConstObject)
            )
            && matches!(
                self.schemas.get(schema_name),
                Some(SchemaNode::Enum { nullable: true, .. })
            )
    }
}

pub enum TagType {
    Literal(String),
    EnumMember(String),
}

impl TagType {
    pub fn into_text(self) -> String {
        match self {
            TagType::Literal(text) | TagType::EnumMember(text) => text,
        }
    }
}

fn as_const_key_type_name(declared: &str) -> String {
    format!("{declared}{AS_CONST_TYPE_SUFFIX}")
}

fn default_true() -> bool {
    true
}

fn default_output() -> PluginOutput {
    PluginOutput::new("types.ts")
}

fn default_enum_style() -> EnumStyle {
    EnumStyle::AsConst
}

impl Default for TsOptions {
    fn default() -> Self {
        Self {
            output: default_output(),
            enum_options: EnumOptions::default(),
            syntax_type: ObjectSyntax::Type,
            strip_readonly: true,
            compact: true,
            overrides: Vec::new(),
        }
    }
}

impl TsOptions {
    pub fn from_config(config: &Config) -> Result<Self> {
        config.plugins.section_or_default(TsPlugin.name())
    }

    pub fn styles(&self) -> Result<TypeStyles> {
        Ok(TypeStyles {
            enum_style: self.enum_options.style,
            syntax: self.syntax_type,
            overrides: OverrideSet::for_kind(
                self.overrides.clone(),
                OverrideKind::SchemaName,
                "plugins.ts.overrides",
            )?,
        })
    }

    pub fn import_path(&self, output: &OutputConfig) -> String {
        specmint::write::relative_import(output, &self.output.path)
    }
}

pub struct OperationTypes<'a> {
    operations: Vec<OperationTypeNames<'a>>,
}

impl<'a> OperationTypes<'a> {
    pub fn new(naming: &Naming, spec: &'a ParsedSpec) -> Self {
        let operations = spec
            .operations
            .iter()
            .enumerate()
            .map(|(index, operation)| {
                OperationTypeNames::allocate(naming, index, operation, &spec.schemas)
            })
            .collect();
        Self { operations }
    }

    pub fn iter(&self) -> std::slice::Iter<'_, OperationTypeNames<'a>> {
        self.operations.iter()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeName {
    pub name: String,
    pub base: String,
    pub dedupe: String,
    pub slot: Slot,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Declares {
    Type,
    InlineEnum,
}

struct Allocator<'n> {
    naming: &'n Naming,
    index: usize,
    declared: Vec<(TypeName, Declares)>,
}

impl Allocator<'_> {
    fn declare(&mut self, part: String, base: String, declares: Declares) -> TypeName {
        let slot = Slot::operation(self.index, part);
        let dedupe = self.naming.dedupe(&slot);
        let type_name = TypeName {
            name: format!("{base}{dedupe}"),
            base,
            dedupe,
            slot,
        };
        self.declared.push((type_name.clone(), declares));
        type_name
    }

    fn assign(&mut self, part: impl Into<String>, base: String) -> String {
        self.declare(part.into(), base, Declares::Type).name
    }

    fn assign_enum(&mut self, part: String, base: String) -> String {
        self.declare(part, base, Declares::InlineEnum).name
    }
}

const PARAM_GROUPS: [ParameterLocation; 4] = [
    ParameterLocation::Path,
    ParameterLocation::Query,
    ParameterLocation::Header,
    ParameterLocation::Cookie,
];

fn param_group_suffix(location: ParameterLocation) -> &'static str {
    match location {
        ParameterLocation::Path => "Path",
        ParameterLocation::Query => "Query",
        ParameterLocation::Header => "Headers",
        ParameterLocation::Cookie => "Cookies",
    }
}

fn options_key(location: ParameterLocation) -> &'static str {
    match location {
        ParameterLocation::Path => "path",
        ParameterLocation::Query => "query",
        ParameterLocation::Header => "headers",
        ParameterLocation::Cookie => "cookies",
    }
}

struct ParamGroup {
    location: ParameterLocation,
    name: String,
    required: bool,
    enums: IndexMap<String, String>,
}

struct StatusType<'a> {
    code: &'a str,
    name: String,
    type_name: TypeName,
    error_code: Option<String>,
    schema: &'a SchemaNode,
    variants: Vec<ContentVariant<'a>>,
    headers: Option<ResponseHeaders<'a>>,
}

enum BodyShape<'a> {
    Schema(&'a SchemaNode),
    Form(&'a SchemaNode),
    Unknown,
    Text,
    Blob,
}

struct ContentVariant<'a> {
    media_type: MediaType,
    content_type: &'a str,
    name: String,
    shape: BodyShape<'a>,
}

struct ResponseHeaders<'a> {
    headers: &'a [ParameterNode],
    group: ParamGroup,
    alias_of: Option<String>,
}

pub struct OperationTypeNames<'a> {
    operation: &'a OperationNode,
    param_groups: Vec<ParamGroup>,
    statuses: Vec<StatusType<'a>>,
    body: Option<TypeName>,
    body_variants: Vec<ContentVariant<'a>>,
    success_alias: Option<TypeName>,
    declared: Vec<(TypeName, Declares)>,
    options: TypeName,
    responses: TypeName,
}

impl<'a> OperationTypeNames<'a> {
    fn inline_enum_values(&self) -> IndexMap<&str, Vec<EnumValue>> {
        let mut values = IndexMap::new();
        let headers = self
            .statuses
            .iter()
            .filter_map(|status| status.headers.as_ref())
            .flat_map(|headers| {
                headers
                    .headers
                    .iter()
                    .map(move |parameter| (&headers.group, parameter))
            });
        let params = self.param_groups.iter().flat_map(|group| {
            self.operation
                .parameters
                .iter()
                .filter(move |p| p.location == group.location)
                .map(move |parameter| (group, parameter))
        });
        for (group, parameter) in params.chain(headers) {
            if let (Some(name), Some(found)) = (
                group.enums.get(&parameter.name),
                enum_values_of(&parameter.schema),
            ) {
                values.insert(name.as_str(), found.to_vec());
            }
        }
        for status in &self.statuses {
            if let (Some(name), Some(found)) = (
                status.error_code.as_deref(),
                collect_error_code_values(status.schema),
            ) {
                values.insert(name, found);
            }
        }
        values
    }

    fn inline_enums(&self) -> Vec<(EnumSubject, Vec<EnumValue>)> {
        let operation = &self.operation.operation_id;
        let params = self.param_groups.iter().flat_map(|group| {
            self.operation
                .parameters
                .iter()
                .filter(move |p| p.location == group.location)
                .filter_map(move |p| {
                    let values = enum_values_of(&p.schema)?;
                    group.enums.get(&p.name)?;
                    Some((
                        EnumSubject::Parameter {
                            operation: operation.clone(),
                            parameter: p.name.clone(),
                        },
                        values.to_vec(),
                    ))
                })
        });
        let error_codes = self.statuses.iter().filter_map(|status| {
            status.error_code.as_ref()?;
            Some((
                EnumSubject::ErrorCode {
                    operation: operation.clone(),
                    status: status.code.to_string(),
                },
                collect_error_code_values(status.schema)?,
            ))
        });
        params.chain(error_codes).collect()
    }

    fn allocate(
        naming: &Naming,
        index: usize,
        operation: &'a OperationNode,
        schemas: &IndexMap<String, SchemaNode>,
    ) -> Self {
        let mut taken = Allocator {
            naming,
            index,
            declared: Vec::new(),
        };
        let base = naming.operation_type_base(&operation.operation_id);
        let mut param_groups = Vec::new();
        for location in PARAM_GROUPS {
            let params: Vec<_> = operation
                .parameters
                .iter()
                .filter(|p| p.location == location)
                .collect();
            if params.is_empty() {
                continue;
            }
            let suffix = param_group_suffix(location);
            let kind = format!("{} parameter", options_key(location));
            let name = taken.assign(format!("{kind} type"), format!("{base}{suffix}"));
            let enums = param_enum_names(&name, &kind, params.iter().copied(), &mut taken);
            param_groups.push(ParamGroup {
                location,
                required: params_required(location, params.iter().copied()),
                name,
                enums,
            });
        }
        let named_statuses = operation
            .responses
            .iter()
            .map(|(code, schema)| {
                let type_name = taken.declare(
                    format!("status {code} response type"),
                    format!("{base}Status{}", naming.status_code_name(code)),
                    Declares::Type,
                );
                let error_code = collect_error_code_values(schema).map(|_| {
                    taken.assign_enum(
                        format!("status {code} error code enum"),
                        format!("{}ErrorCode", type_name.name),
                    )
                });
                (code.as_str(), schema, type_name, error_code)
            })
            .collect::<Vec<_>>();
        let body = (operation.request_body.is_some() || !operation.request_content.is_empty())
            .then(|| {
                taken.declare(
                    "request body type".to_string(),
                    format!("{base}Body"),
                    Declares::Type,
                )
            });
        let success_alias = operation
            .responses
            .iter()
            .find(|(code, _)| code.starts_with('2'))
            .filter(|(_, schema)| {
                !matches!(
                    schema,
                    SchemaNode::Ref { name }
                        if schemas.contains_key(name)
                            && naming.schema_type_name(name) == format!("{base}Response")
                )
            })
            .map(|_| {
                taken.declare(
                    "success response type".to_string(),
                    format!("{base}Response"),
                    Declares::Type,
                )
            });
        let status_variants = named_statuses
            .iter()
            .map(|(code, _, type_name, _)| {
                let part_of = format!("status {code} response");
                let content = operation
                    .response_content
                    .get(*code)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let entries = content
                    .iter()
                    .filter_map(|content| {
                        let schema = content.schema.as_ref()?;
                        Some((content, response_body_shape(&content.media_type(), schema)))
                    })
                    .collect();
                content_variants(entries, (&type_name.name, &part_of), naming, &mut taken)
            })
            .collect::<Vec<_>>();
        let mut header_sets: Vec<(&'a [ParameterNode], String)> = Vec::new();
        let status_headers = named_statuses
            .iter()
            .map(|(code, ..)| {
                let headers = operation
                    .response_headers
                    .get(*code)
                    .filter(|headers| !headers.is_empty())?;
                let name = taken.assign(
                    format!("status {code} headers type"),
                    format!("{base}Status{}Headers", naming.status_code_name(code)),
                );
                let alias_of = header_sets
                    .iter()
                    .find(|(seen, _)| *seen == headers.as_slice())
                    .map(|(_, first)| first.clone());
                let enums = if alias_of.is_some() {
                    IndexMap::new()
                } else {
                    header_sets.push((headers, name.clone()));
                    param_enum_names(
                        &name,
                        &format!("status {code} header"),
                        headers.iter(),
                        &mut taken,
                    )
                };
                Some(ResponseHeaders {
                    headers,
                    group: ParamGroup {
                        location: ParameterLocation::Header,
                        required: false,
                        name,
                        enums,
                    },
                    alias_of,
                })
            })
            .collect::<Vec<_>>();
        let statuses = named_statuses
            .into_iter()
            .zip(status_variants)
            .zip(status_headers)
            .map(
                |(((code, schema, type_name, error_code), variants), headers)| StatusType {
                    code,
                    name: type_name.name.clone(),
                    type_name,
                    error_code,
                    schema,
                    variants,
                    headers,
                },
            )
            .collect::<Vec<_>>();
        let body_variants = match &body {
            Some(body_name) => content_variants(
                operation
                    .request_content
                    .iter()
                    .map(|content| (content, request_body_shape(content)))
                    .collect(),
                (&body_name.name, "request body"),
                naming,
                &mut taken,
            ),
            None => Vec::new(),
        };
        let options = taken.declare(
            "options type".to_string(),
            format!("{base}Options"),
            Declares::Type,
        );
        let responses = taken.declare(
            "responses type".to_string(),
            format!("{base}Responses"),
            Declares::Type,
        );
        Self {
            operation,
            param_groups,
            statuses,
            body,
            body_variants,
            success_alias,
            declared: taken.declared,
            options,
            responses,
        }
    }

    pub fn operation(&self) -> &'a OperationNode {
        self.operation
    }

    pub fn statuses(&self) -> impl Iterator<Item = (&'a str, &str, &'a SchemaNode)> + '_ {
        self.statuses
            .iter()
            .map(|status| (status.code, status.name.as_str(), status.schema))
    }

    pub fn status_type(&self, code: &str) -> Option<&str> {
        self.statuses
            .iter()
            .find(|status| status.code == code)
            .map(|status| status.name.as_str())
    }

    pub fn success_status(&self) -> Option<&'a str> {
        self.operation
            .responses
            .keys()
            .find(|code| code.starts_with('2'))
            .map(String::as_str)
    }

    pub fn success_alias(&self) -> Option<&str> {
        self.success_alias_name().map(|alias| alias.name.as_str())
    }

    pub fn success_alias_name(&self) -> Option<&TypeName> {
        self.success_alias.as_ref()
    }

    pub fn status_names(&self) -> impl Iterator<Item = (&'a str, &TypeName, &'a SchemaNode)> + '_ {
        self.statuses
            .iter()
            .map(|status| (status.code, &status.type_name, status.schema))
    }

    pub fn success_data_type(&self) -> Option<&str> {
        self.success_alias()
            .or_else(|| self.status_type(self.success_status()?))
    }

    pub fn body(&self) -> Option<&str> {
        self.body_name().map(|body| body.name.as_str())
    }

    pub fn body_name(&self) -> Option<&TypeName> {
        self.body.as_ref()
    }

    pub fn params(&self, location: ParameterLocation) -> Option<&str> {
        self.param_groups
            .iter()
            .find(|group| group.location == location)
            .map(|group| group.name.as_str())
    }

    fn param_group(&self, location: ParameterLocation) -> Option<&ParamGroup> {
        self.param_groups
            .iter()
            .find(|group| group.location == location)
    }

    pub fn options(&self) -> &str {
        &self.options.name
    }

    pub fn responses(&self) -> &str {
        &self.responses.name
    }

    pub fn options_name(&self) -> &TypeName {
        &self.options
    }

    pub fn responses_name(&self) -> &TypeName {
        &self.responses
    }

    pub fn response_headers(&self, code: &str) -> Option<&str> {
        self.statuses
            .iter()
            .find(|status| status.code == code)
            .and_then(|status| status.headers.as_ref())
            .map(|headers| headers.group.name.as_str())
    }
}

fn param_enum_names<'p>(
    group_name: &str,
    group_part: &str,
    params: impl Iterator<Item = &'p ParameterNode>,
    taken: &mut Allocator<'_>,
) -> IndexMap<String, String> {
    params
        .filter(|p| enum_values_of(&p.schema).is_some())
        .map(|p| {
            let enum_name = format!("{group_name}{}", to_case(&p.name, CaseStyle::PascalCase));
            let part = format!("`{}` {group_part} enum", p.name);
            (p.name.clone(), taken.assign_enum(part, enum_name))
        })
        .collect()
}

fn params_required<'p>(
    location: ParameterLocation,
    mut params: impl Iterator<Item = &'p ParameterNode>,
) -> bool {
    location != ParameterLocation::Cookie && params.any(|p| p.required)
}

fn content_variants<'a>(
    entries: Vec<(&'a MediaContent, BodyShape<'a>)>,
    (base_name, part_of): (&str, &str),
    naming: &Naming,
    taken: &mut Allocator<'_>,
) -> Vec<ContentVariant<'a>> {
    if entries.len() < 2 {
        return Vec::new();
    }
    entries
        .into_iter()
        .map(|(content, shape)| {
            let media_type = content.media_type();
            let suffix = naming.content_type_name(&media_type);
            let part = format!("`{}` {part_of} type", content.content_type);
            ContentVariant {
                media_type,
                content_type: &content.content_type,
                name: taken.assign(part, format!("{base_name}{suffix}")),
                shape,
            }
        })
        .collect()
}

fn is_binary_string(schema: &SchemaNode) -> bool {
    matches!(
        schema,
        SchemaNode::Primitive {
            primitive: PrimitiveKind::String,
            format: Some(format),
            ..
        } if format == "binary"
    )
}

fn request_body_shape(content: &MediaContent) -> BodyShape<'_> {
    let media_type = content.media_type();
    let sends_bytes = !media_type.is_json()
        && !media_type.is_form_urlencoded()
        && !media_type.is_multipart_form();
    match &content.schema {
        None if media_type.is_binary() => BodyShape::Blob,
        None if media_type.essence().starts_with("text/") => BodyShape::Text,
        None => BodyShape::Unknown,
        Some(schema) if sends_bytes && is_binary_string(schema) => BodyShape::Blob,
        Some(schema) if media_type.is_multipart_form() => BodyShape::Form(schema),
        Some(schema) => BodyShape::Schema(schema),
    }
}

fn child_schemas(schema: &SchemaNode) -> Vec<&SchemaNode> {
    match schema {
        SchemaNode::Object {
            properties,
            additional_properties,
            ..
        } => properties
            .values()
            .chain(additional_properties.as_deref())
            .collect(),
        SchemaNode::Array { items, .. } => vec![items],
        SchemaNode::AllOf { items, .. }
        | SchemaNode::OneOf { items, .. }
        | SchemaNode::AnyOf { items, .. } => items.iter().collect(),
        _ => Vec::new(),
    }
}

fn contains_binary<'s>(
    schema: &'s SchemaNode,
    schemas: &'s SchemaMap,
    seen: &mut HashSet<&'s str>,
) -> bool {
    match schema {
        SchemaNode::Ref { name } => {
            seen.insert(name)
                && schemas
                    .get(name)
                    .is_some_and(|resolved| contains_binary(resolved, schemas, seen))
        }
        _ => {
            is_binary_string(schema)
                || child_schemas(schema)
                    .into_iter()
                    .any(|child| contains_binary(child, schemas, seen))
        }
    }
}

fn reachable(roots: Vec<&SchemaNode>, schemas: &SchemaMap) -> IndexSet<String> {
    let mut found = IndexSet::new();
    let mut pending = roots;
    while let Some(schema) = pending.pop() {
        match schema {
            SchemaNode::Ref { name } => {
                if found.insert(name.clone()) {
                    pending.extend(schemas.get(name));
                }
            }
            _ => pending.extend(child_schemas(schema)),
        }
    }
    found
}

pub fn blob_schema_names(spec: &ParsedSpec) -> IndexSet<String> {
    let mut as_bytes = Vec::new();
    let mut as_text = Vec::new();
    for operation in &spec.operations {
        for content in &operation.request_content {
            let media_type = content.media_type();
            let Some(schema) = &content.schema else {
                continue;
            };
            if media_type.is_multipart_form() || media_type.is_binary() {
                as_bytes.push(schema);
            } else if media_type.is_json() || media_type.is_form_urlencoded() {
                as_text.push(schema);
            } else {
                as_bytes.push(schema);
            }
        }
        for (status, schema) in &operation.responses {
            let binary_only = operation
                .response_content
                .get(status)
                .is_some_and(|contents| {
                    contents
                        .iter()
                        .all(|content| content.media_type().is_binary())
                });
            if !binary_only {
                as_text.push(schema);
            }
        }
        as_text.extend(
            operation
                .response_content
                .values()
                .flatten()
                .filter(|content| !content.media_type().is_binary())
                .filter_map(|content| content.schema.as_ref()),
        );
        as_text.extend(
            operation
                .parameters
                .iter()
                .chain(operation.response_headers.values().flatten())
                .map(|parameter| &parameter.schema),
        );
    }
    let shared = reachable(as_text, &spec.schemas);
    reachable(as_bytes, &spec.schemas)
        .into_iter()
        .filter(|name| !shared.contains(name))
        .filter(|name| {
            spec.schemas
                .get(name)
                .is_some_and(|schema| contains_binary(schema, &spec.schemas, &mut HashSet::new()))
        })
        .collect()
}

fn keeps_binary_as_string(name: &str, schemas: &SchemaMap, blobs: &IndexSet<String>) -> bool {
    !blobs.contains(name)
        && schemas
            .get(name)
            .is_some_and(|schema| contains_binary(schema, schemas, &mut HashSet::new()))
}

pub fn shared_binary_types(
    operation: &OperationNode,
    schemas: &SchemaMap,
    blobs: &IndexSet<String>,
    strip_readonly: bool,
) -> Vec<String> {
    let mut found = IndexSet::new();
    let mut pending: Vec<&SchemaNode> = operation
        .request_content
        .iter()
        .filter(|content| {
            let media_type = content.media_type();
            !media_type.is_json() && !media_type.is_form_urlencoded()
        })
        .filter_map(|content| content.schema.as_ref())
        .collect();
    let circular = find_circular_names(&build_ref_graph(schemas));
    let mut seen = HashSet::new();
    while let Some(schema) = pending.pop() {
        let SchemaNode::Ref { name } = schema else {
            pending.extend(child_schemas(schema));
            continue;
        };
        let Some(resolved) = schemas.get(name) else {
            continue;
        };
        if !seen.insert(name) {
            continue;
        }
        let inlined = strip_readonly && ref_should_expand_for_strip_readonly(resolved);
        let named = !inlined || circular.contains(name);
        if named && keeps_binary_as_string(name, schemas, blobs) {
            found.insert(name.clone());
        }
        if inlined || !keeps_binary_as_string(name, schemas, blobs) {
            pending.push(resolved);
        }
    }
    found.into_iter().collect()
}

fn recursive_read_only_types(operation: &OperationNode, schemas: &SchemaMap) -> Vec<String> {
    let circular = find_circular_names(&build_ref_graph(schemas));
    let roots = operation
        .request_content
        .iter()
        .filter_map(|content| content.schema.as_ref())
        .collect();
    reachable(roots, schemas)
        .into_iter()
        .filter(|name| {
            circular.contains(name)
                && schemas
                    .get(name)
                    .is_some_and(ref_should_expand_for_strip_readonly)
                && reachable(vec![&SchemaNode::Ref { name: name.clone() }], schemas)
                    .iter()
                    .filter_map(|reached| schemas.get(reached))
                    .any(has_read_only)
        })
        .collect()
}

fn has_read_only(schema: &SchemaNode) -> bool {
    matches!(
        schema,
        SchemaNode::Object {
            readonly_properties,
            ..
        } if !readonly_properties.is_empty()
    ) || child_schemas(schema).into_iter().any(has_read_only)
}

pub fn request_body_as_typed(
    schema: &SchemaNode,
    schemas: &SchemaMap,
    blobs: Option<&IndexSet<String>>,
) -> SchemaNode {
    fn rewrite<'s>(
        schema: &mut SchemaNode,
        schemas: &'s SchemaMap,
        blobs: Option<&IndexSet<String>>,
        open: &mut Vec<&'s str>,
    ) {
        match schema {
            SchemaNode::Ref { name } => {
                let Some((name, resolved)) = schemas.get_key_value(name) else {
                    return;
                };
                let differs = || {
                    blobs.is_some_and(|blobs| {
                        reachable(vec![&SchemaNode::Ref { name: name.clone() }], schemas)
                            .iter()
                            .any(|reached| keeps_binary_as_string(reached, schemas, blobs))
                    })
                };
                if !open.contains(&name.as_str())
                    && ref_should_expand_for_strip_readonly(resolved)
                    && differs()
                {
                    *schema = resolved.clone();
                    open.push(name);
                    rewrite(schema, schemas, blobs, open);
                    open.pop();
                }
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
                properties
                    .values_mut()
                    .chain(additional_properties.as_deref_mut())
                    .for_each(|child| rewrite(child, schemas, blobs, open));
            }
            SchemaNode::Array { items, .. } => rewrite(items, schemas, blobs, open),
            SchemaNode::AllOf { items, .. }
            | SchemaNode::OneOf { items, .. }
            | SchemaNode::AnyOf { items, .. } => items
                .iter_mut()
                .for_each(|child| rewrite(child, schemas, blobs, open)),
            _ => {}
        }
    }
    let mut typed = schema.clone();
    rewrite(&mut typed, schemas, blobs, &mut Vec::new());
    typed
}

pub fn body_types_binary_as_blob(operation: &OperationNode) -> bool {
    operation.default_request_content().is_some_and(|content| {
        matches!(
            request_body_shape(content),
            BodyShape::Form(_) | BodyShape::Blob
        )
    })
}

fn is_vendor_json(media_type: &MediaType) -> bool {
    let essence = media_type.essence();
    essence
        .split_once('/')
        .is_some_and(|(_, subtype)| subtype.starts_with("vnd."))
        && !["xml", "yaml", "yml", "csv"]
            .iter()
            .any(|suffix| essence.ends_with(suffix))
}

fn response_body_shape<'a>(media_type: &MediaType, schema: &'a SchemaNode) -> BodyShape<'a> {
    let essence = media_type.essence();
    if media_type.is_binary() {
        return BodyShape::Blob;
    }
    if matches!(schema, SchemaNode::Unknown { .. }) {
        return if essence.starts_with("text/") {
            BodyShape::Text
        } else {
            BodyShape::Unknown
        };
    }
    if matches!(
        schema,
        SchemaNode::Primitive {
            primitive: PrimitiveKind::String,
            ..
        }
    ) {
        return BodyShape::Schema(schema);
    }
    let reads_as_text = essence.starts_with("text/")
        || (!essence.is_empty()
            && !media_type.is_json()
            && !essence.contains('*')
            && !is_vendor_json(media_type));
    if reads_as_text {
        BodyShape::Text
    } else {
        BodyShape::Schema(schema)
    }
}

impl Plugin for TsPlugin {
    fn name(&self) -> &'static str {
        "ts"
    }

    fn options_schema(&self, generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        generator.subschema_for::<TsOptions>()
    }

    fn check_options(&self, config: &Config) -> Result<()> {
        TsOptions::from_config(config).map(|_| ())
    }

    fn output_files(&self, config: &Config) -> Result<Vec<PathBuf>> {
        Ok(vec![PathBuf::from(
            TsOptions::from_config(config)?.output.path,
        )])
    }

    fn declared_names(&self, ctx: &PluginContext<'_>) -> Result<Vec<Declaration>> {
        let options = TsOptions::from_config(ctx.config)?;
        let styles = options.styles()?;
        let schema_types = SchemaTypeNames::new(ctx.naming, &styles, &ctx.spec.schemas);
        let scope = Scope::File(options.output.path.clone());
        let mut declarations = Vec::new();
        let mut declare = |name: String, slot: &Slot| {
            declarations.push(Declaration::new(scope.clone(), name, slot.clone()));
        };
        for global in GLOBALS_IN_TYPES {
            declare(global.to_string(), &Slot::Reserved);
        }
        for (name, schema) in &ctx.spec.schemas {
            let slot = Slot::Schema(name.clone());
            let type_name = ctx.naming.schema_type_name(name);
            if styles.enum_shape(name, schema) == Some(EnumShape::AsConstObject) {
                declare(ctx.naming.enum_object_name(&type_name), &slot);
                declare(schema_types.reference_type_name(name), &slot);
            } else {
                declare(type_name, &slot);
            }
        }
        for operation in OperationTypes::new(ctx.naming, ctx.spec).iter() {
            let values: IndexMap<&str, Vec<EnumValue>> = operation.inline_enum_values();
            for (type_name, declares) in &operation.declared {
                let shape = values
                    .get(type_name.name.as_str())
                    .filter(|_| *declares == Declares::InlineEnum)
                    .map(|values| styles.inline_enum_shape(values));
                if shape == Some(EnumShape::AsConstObject) {
                    declare(
                        ctx.naming.enum_object_name(&type_name.name),
                        &type_name.slot,
                    );
                    declare(as_const_key_type_name(&type_name.name), &type_name.slot);
                } else {
                    declare(type_name.name.clone(), &type_name.slot);
                }
            }
        }
        Ok(declarations)
    }

    fn warnings(&self, ctx: &PluginContext<'_>, _selected: &[&str]) -> Result<Vec<String>> {
        let options = TsOptions::from_config(ctx.config)?;
        let path = &options.output.path;
        let mut recursive = Vec::new();
        if options.strip_readonly {
            for operation in &ctx.spec.operations {
                recursive.extend(
                    recursive_read_only_types(operation, &ctx.spec.schemas)
                        .into_iter()
                        .map(|name| {
                            let id = &operation.operation_id;
                            let name = ctx.naming.schema_type_name(&name);
                            format!(
                                "the request body of {id} is recursive through {name}, so {name} keeps its read-only properties below the first level"
                            )
                        }),
                );
            }
        }
        let styles = options.styles()?;
        let schema_types = SchemaTypeNames::new(ctx.naming, &styles, &ctx.spec.schemas);
        let widened = render_types(ctx.spec, &schema_types, &options)
            .map(|(_, widened)| widened)
            .unwrap_or_default();
        let mut warnings: Vec<String> = styles
            .enum_fallbacks(ctx.spec, ctx.naming)
            .into_iter()
            .map(|EnumFallback { subject, shape }| {
                let form = match shape {
                    EnumShape::LiteralType => "a literal type",
                    EnumShape::TsEnum | EnumShape::AsConstObject => "an `as const` object",
                };
                format!(
                    "{subject} has a boolean value, which a TypeScript `enum` member cannot hold, so {path} writes it as {form}"
                )
            })
            .chain(recursive)
            .collect();
        warnings.extend(widened.into_iter().map(|subject| {
            format!(
                "{subject} has additionalProperties beside properties of another type, so {path} widens its index signature to their types: an extra key of one of those types type-checks"
            )
        }));
        Ok(warnings)
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = TsOptions::from_config(ctx.config)?;
        let styles = options.styles()?;
        let schema_types = SchemaTypeNames::new(ctx.naming, &styles, &ctx.spec.schemas);
        let (body, _) = render_types(ctx.spec, &schema_types, &options)?;
        let contents = if options.compact {
            compact_blank_lines(&body)
        } else {
            body
        };

        Ok(vec![OutputFile {
            relative_path: PathBuf::from(options.output.path),
            contents,
        }])
    }
}

fn render_types(
    spec: &ParsedSpec,
    schema_types: &SchemaTypeNames<'_>,
    types_cfg: &TsOptions,
) -> Result<(String, Vec<String>)> {
    let mut out = String::new();
    let mut widened = Vec::new();

    let blobs = blob_schema_names(spec);
    let blob_types = schema_types.with_binary_as_blob();
    for (name, schema) in &spec.schemas {
        let type_name = schema_types.naming.schema_type_name(name);
        let types = if blobs.contains(name) {
            &blob_types
        } else {
            schema_types
        };
        write_declaration(&mut out, name, &type_name, schema, types)?;
        out.push('\n');
        if schema_types.widened.take() {
            widened.push(name.clone());
        }
    }

    for op_names in OperationTypes::new(schema_types.naming, spec).iter() {
        let op = op_names.operation();

        for group in &op_names.param_groups {
            write_param_group(&mut out, group, &op.parameters, schema_types)?;
        }

        for status in &op_names.statuses {
            write_response_type(&mut out, status, schema_types)?;
            write_content_variants(&mut out, &status.variants, schema_types, None)?;
        }

        for headers in op_names.statuses.iter().filter_map(|s| s.headers.as_ref()) {
            match &headers.alias_of {
                Some(first) => {
                    let _ = writeln!(out, "export type {} = {first};", headers.group.name);
                    out.push('\n');
                }
                None => write_param_group(&mut out, &headers.group, headers.headers, schema_types)?,
            }
        }

        if let (Some(alias), Some(target)) = (
            op_names.success_alias(),
            op_names
                .success_status()
                .and_then(|code| op_names.status_type(code)),
        ) {
            let _ = writeln!(out, "export type {alias} = {target};");
            out.push('\n');
        }

        if let Some(body_name) = op_names.body() {
            let ts = match (
                &op.request_body,
                op.default_request_content().map(request_body_shape),
            ) {
                (Some(body), Some(BodyShape::Form(_))) => schema_to_ts(
                    body,
                    &schema_types.with_binary_as_blob(),
                    types_cfg.strip_readonly,
                )?,
                (_, Some(BodyShape::Blob)) => "Blob".to_string(),
                (Some(body), _) => schema_to_ts(body, schema_types, types_cfg.strip_readonly)?,
                (None, Some(BodyShape::Text)) => "string".to_string(),
                (None, _) => "unknown".to_string(),
            };
            let _ = writeln!(out, "export type {body_name} = {ts};");
            out.push('\n');
        }
        write_content_variants(
            &mut out,
            &op_names.body_variants,
            schema_types,
            Some(types_cfg.strip_readonly),
        )?;

        write_options_type(&mut out, op_names);
        write_responses_type(&mut out, op_names);
        if schema_types.widened.take() {
            widened.push(format!("operation {}", op.operation_id));
        }
    }

    Ok((out, widened))
}

fn write_content_variants(
    out: &mut String,
    variants: &[ContentVariant<'_>],
    schema_types: &SchemaTypeNames<'_>,
    request_strip_readonly: Option<bool>,
) -> Result<()> {
    let strip_readonly = request_strip_readonly.unwrap_or(false);
    for variant in variants {
        let ts = match variant.shape {
            BodyShape::Schema(schema) if request_strip_readonly.is_some() => {
                schema_to_ts(schema, schema_types, strip_readonly)?
            }
            BodyShape::Schema(schema) => {
                schema_to_ts(&schema.without_write_only(), schema_types, false)?
            }
            BodyShape::Form(schema) => {
                schema_to_ts(schema, &schema_types.with_binary_as_blob(), strip_readonly)?
            }
            BodyShape::Unknown => "any".to_string(),
            BodyShape::Text => "string".to_string(),
            BodyShape::Blob => "Blob".to_string(),
        };
        let _ = writeln!(out, "export type {} = {ts};", variant.name);
        out.push('\n');
    }
    Ok(())
}

fn write_options_type(out: &mut String, op_names: &OperationTypeNames<'_>) {
    let op = op_names.operation();
    let mut groups = Vec::new();
    for location in PARAM_GROUPS {
        let key = options_key(location);
        match op_names.param_group(location) {
            Some(group) => groups.push(format!(
                "{key}{}: {};",
                if group.required { "" } else { "?" },
                group.name
            )),
            None if location == ParameterLocation::Cookie => {}
            None => groups.push(format!("{key}?: never;")),
        }
    }
    let body_field = |body: &str| {
        if op.request_body_required {
            format!("body: {body};")
        } else {
            format!("body?: {body};")
        }
    };
    let name = op_names.options();
    if op_names.body_variants.is_empty() {
        let body = op_names
            .body()
            .map_or("body?: never;".to_string(), body_field);
        let _ = writeln!(out, "export type {name} = {{");
        write_option_fields(out, "  ", std::iter::once(body).chain(groups));
        let _ = writeln!(out, "}};");
    } else {
        let _ = writeln!(out, "export type {name} =");
        let default = op
            .default_request_content()
            .map(|content| content.content_type.as_str());
        for variant in &op_names.body_variants {
            let content_type = quote(variant.content_type);
            let optional = if Some(variant.content_type) == default {
                "?"
            } else {
                ""
            };
            let content_type_field =
                format!("contentType{optional}: {content_type} | {{ request: {content_type} }};");
            let _ = writeln!(out, "  | {{");
            write_option_fields(
                out,
                "      ",
                std::iter::once(body_field(&variant.name))
                    .chain(groups.iter().cloned())
                    .chain(std::iter::once(content_type_field)),
            );
            let _ = writeln!(out, "    }}");
        }
        out.pop();
        out.push_str(";\n");
    }
    out.push('\n');
}

fn write_option_fields(out: &mut String, indent: &str, fields: impl Iterator<Item = String>) {
    for field in fields {
        let _ = writeln!(out, "{indent}{field}");
    }
}

fn write_responses_type(out: &mut String, op_names: &OperationTypeNames<'_>) {
    let name = op_names.responses();
    let _ = writeln!(out, "export type {name} = {{");
    for status in &op_names.statuses {
        let key = property_key(&status.code.to_ascii_lowercase());
        if status.variants.is_empty() {
            let _ = writeln!(out, "  {key}: {};", status.name);
            continue;
        }
        let _ = writeln!(out, "  {key}:");
        for variant in &status.variants {
            let content_type = quote(variant.media_type.essence());
            let _ = writeln!(
                out,
                "    | {{ contentType: {content_type}; data: {} }}",
                variant.name
            );
        }
        out.pop();
        out.push_str(";\n");
    }
    let _ = writeln!(out, "}};");
    out.push('\n');
}

fn write_param_group(
    out: &mut String,
    group: &ParamGroup,
    parameters: &[ParameterNode],
    schema_types: &SchemaTypeNames<'_>,
) -> Result<()> {
    let mut fields = Vec::new();
    for p in parameters.iter().filter(|p| p.location == group.location) {
        let ts = match (enum_values_of(&p.schema), group.enums.get(&p.name)) {
            (Some(values), Some(enum_name)) => {
                let reference = write_inline_enum(out, enum_name, values, schema_types)?;
                out.push('\n');
                reference
            }
            _ => schema_to_ts(&p.schema, schema_types, false)?,
        };
        fields.push((p.name.as_str(), !p.required, ts));
    }

    let group_name = &group.name;
    let _ = writeln!(out, "export type {group_name} = {{");
    for (name, optional, ts) in fields {
        let key = property_key(name);
        if optional {
            let _ = writeln!(out, "  {key}?: {ts};");
        } else {
            let _ = writeln!(out, "  {key}: {ts};");
        }
    }
    let _ = writeln!(out, "}};");
    out.push('\n');
    Ok(())
}

fn write_response_type(
    out: &mut String,
    status: &StatusType<'_>,
    schema_types: &SchemaTypeNames<'_>,
) -> Result<()> {
    let type_name = &status.name;
    if let (Some(values), Some(error_code_name)) =
        (collect_error_code_values(status.schema), &status.error_code)
    {
        let reference = write_inline_enum(out, error_code_name, &values, schema_types)?;
        out.push('\n');
        let rewritten = rewrite_error_code_refs(status.schema, &reference);
        let rewritten = rewritten.without_write_only();
        let ts = schema_to_ts(&rewritten, schema_types, false)?;
        let _ = writeln!(out, "export type {type_name} = {ts};");
        out.push('\n');
        return Ok(());
    }

    let schema = status.schema.without_write_only();
    let ts = schema_to_ts(&schema, schema_types, false)?;
    let _ = writeln!(out, "export type {type_name} = {ts};");
    out.push('\n');
    Ok(())
}

fn write_inline_enum(
    out: &mut String,
    type_name: &str,
    values: &[EnumValue],
    schema_types: &SchemaTypeNames<'_>,
) -> Result<String> {
    match schema_types.styles.inline_enum_shape(values) {
        EnumShape::AsConstObject => {
            let key_type_name = as_const_key_type_name(type_name);
            write_as_const_object(out, type_name, &key_type_name, values, schema_types.naming);
            Ok(key_type_name)
        }
        EnumShape::TsEnum | EnumShape::LiteralType => {
            write_ts_enum(out, type_name, type_name, values, schema_types.naming);
            Ok(type_name.to_string())
        }
    }
}

fn write_as_const_object(
    out: &mut String,
    type_name: &str,
    key_type_name: &str,
    values: &[EnumValue],
    naming: &Naming,
) {
    let object_name = naming.enum_object_name(type_name);
    let _ = writeln!(out, "export const {object_name} = {{");
    for value in values {
        let (key, literal) = match value {
            EnumValue::String(s) => (s.clone(), quote(s)),
            EnumValue::Number(n) => (n.to_string(), n.to_string()),
            EnumValue::Bool(b) => (b.to_string(), b.to_string()),
            EnumValue::Null => ("null".to_string(), "null".to_string()),
        };
        let _ = writeln!(out, "  {}: {literal},", property_key(&key));
    }
    let _ = writeln!(out, "}} as const;");
    out.push('\n');
    let _ = writeln!(
        out,
        "export type {key_type_name} = (typeof {object_name})[keyof typeof {object_name}];"
    );
}

fn write_ts_enum(
    out: &mut String,
    schema_name: &str,
    type_name: &str,
    values: &[EnumValue],
    naming: &Naming,
) {
    let _ = writeln!(out, "export enum {type_name} {{");
    let members = naming.enum_members(schema_name, type_name, values);
    for (member, value) in members.iter().zip(values) {
        let literal = match value {
            EnumValue::String(s) => quote(s),
            EnumValue::Number(n) => n.to_string(),
            EnumValue::Bool(b) => b.to_string(),
            EnumValue::Null => "null".to_string(),
        };
        let _ = writeln!(out, "  {member} = {literal},");
    }
    let _ = writeln!(out, "}}");
}

fn enum_values_of(schema: &SchemaNode) -> Option<&[EnumValue]> {
    match schema {
        SchemaNode::Enum { values, .. } => Some(values.as_slice()),
        SchemaNode::AllOf { items, .. } if items.len() == 1 => enum_values_of(&items[0]),
        _ => None,
    }
}

fn collect_error_code_values(schema: &SchemaNode) -> Option<Vec<EnumValue>> {
    let mut out = Vec::new();
    collect_error_code_values_into(schema, &mut out);
    if out.is_empty() { None } else { Some(out) }
}

fn collect_error_code_values_into(schema: &SchemaNode, out: &mut Vec<EnumValue>) {
    match schema {
        SchemaNode::Object { properties, .. } => {
            if let Some(code_schema) = properties.get("error_code")
                && let Some(values) = enum_values_of(code_schema)
            {
                for v in values {
                    if !out.contains(v) {
                        out.push(v.clone());
                    }
                }
            }
        }
        SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
            for item in items {
                collect_error_code_values_into(item, out);
            }
        }
        SchemaNode::AllOf { items, .. } => {
            for item in items {
                collect_error_code_values_into(item, out);
            }
        }
        _ => {}
    }
}

fn rewrite_error_code_refs(schema: &SchemaNode, error_code_name: &str) -> SchemaNode {
    match schema {
        SchemaNode::Object {
            properties,
            required,
            readonly_properties,
            writeonly_properties,
            additional_properties,
            nullable,
            description,
        } => {
            let mut properties = properties.clone();
            if let Some(code_schema) = properties.get("error_code")
                && enum_values_of(code_schema).is_some()
            {
                let code_nullable = match code_schema {
                    SchemaNode::Enum { nullable, .. } => *nullable,
                    SchemaNode::AllOf { nullable, .. } => *nullable,
                    _ => false,
                };
                let ref_node = SchemaNode::Ref {
                    name: error_code_name.to_string(),
                };
                properties.insert(
                    "error_code".into(),
                    if code_nullable {
                        SchemaNode::AllOf {
                            items: vec![ref_node],
                            nullable: true,
                        }
                    } else {
                        ref_node
                    },
                );
            }
            SchemaNode::Object {
                properties,
                required: required.clone(),
                readonly_properties: readonly_properties.clone(),
                writeonly_properties: writeonly_properties.clone(),
                additional_properties: additional_properties.clone(),
                nullable: *nullable,
                description: description.clone(),
            }
        }
        SchemaNode::OneOf {
            items,
            nullable,
            discriminator,
        } => SchemaNode::OneOf {
            items: items
                .iter()
                .map(|i| rewrite_error_code_refs(i, error_code_name))
                .collect(),
            nullable: *nullable,
            discriminator: discriminator.clone(),
        },
        SchemaNode::AnyOf {
            items,
            nullable,
            discriminator,
        } => SchemaNode::AnyOf {
            items: items
                .iter()
                .map(|i| rewrite_error_code_refs(i, error_code_name))
                .collect(),
            nullable: *nullable,
            discriminator: discriminator.clone(),
        },
        SchemaNode::AllOf { items, nullable } => SchemaNode::AllOf {
            items: items
                .iter()
                .map(|i| rewrite_error_code_refs(i, error_code_name))
                .collect(),
            nullable: *nullable,
        },
        other => other.clone(),
    }
}

fn write_declaration(
    out: &mut String,
    schema_name: &str,
    type_name: &str,
    schema: &SchemaNode,
    schema_types: &SchemaTypeNames<'_>,
) -> Result<()> {
    match (schema, schema_types.styles.enum_shape(schema_name, schema)) {
        (SchemaNode::Enum { values, .. }, Some(EnumShape::TsEnum)) => {
            write_ts_enum(out, schema_name, type_name, values, schema_types.naming);
        }
        (SchemaNode::Enum { values, .. }, Some(EnumShape::AsConstObject)) => {
            let key_type_name = schema_types.reference_type_name(schema_name);
            write_as_const_object(out, type_name, &key_type_name, values, schema_types.naming);
        }
        (
            SchemaNode::Object {
                nullable: false, ..
            },
            _,
        ) if schema_types.styles.syntax(schema_name) == ObjectSyntax::Interface => {
            let body = object_interface_body(schema, schema_types, false)?;
            let _ = writeln!(out, "export interface {type_name} {body}");
        }
        _ => {
            let ts = schema_to_ts(schema, schema_types, false)?;
            let _ = writeln!(out, "export type {type_name} = {ts};");
        }
    }
    Ok(())
}

fn object_interface_body(
    schema: &SchemaNode,
    schema_types: &SchemaTypeNames<'_>,
    strip_readonly: bool,
) -> Result<String> {
    let SchemaNode::Object {
        properties,
        required,
        readonly_properties,
        writeonly_properties: _,
        additional_properties,
        ..
    } = schema
    else {
        return Err(specmint::error::Error::plugin(
            "ts",
            "interface body requires an object schema",
        ));
    };

    object_body(
        properties,
        required,
        readonly_properties,
        additional_properties.as_deref(),
        schema_types,
        strip_readonly,
    )
}

fn object_body(
    properties: &IndexMap<String, SchemaNode>,
    required: &[String],
    readonly_properties: &[String],
    additional_properties: Option<&SchemaNode>,
    schema_types: &SchemaTypeNames<'_>,
    strip_readonly: bool,
) -> Result<String> {
    let mut body = String::from("{\n");
    let mut fields = Vec::new();
    for (prop, prop_schema) in properties {
        if strip_readonly && readonly_properties.iter().any(|r| r == prop) {
            continue;
        }
        let optional = !required.iter().any(|r| r == prop);
        let ts = schema_to_ts(prop_schema, schema_types, strip_readonly)?;
        let key = property_key(prop);
        if let Some(desc) = prop_schema_description(prop_schema) {
            let _ = writeln!(body, "  /**");
            let _ = writeln!(body, "   * {desc}");
            let _ = writeln!(body, "   */");
        }
        if optional {
            let _ = writeln!(body, "  {key}?: {ts};");
        } else {
            let _ = writeln!(body, "  {key}: {ts};");
        }
        fields.push((optional, ts));
    }
    if let Some(additional) = additional_properties {
        let ts = schema_to_ts(additional, schema_types, strip_readonly)?;
        let index = index_type(ts, &fields, schema_types);
        let _ = writeln!(body, "  [key: string]: {index};");
    }
    body.push('}');
    Ok(body)
}

fn index_type(
    additional: String,
    fields: &[(bool, String)],
    schema_types: &SchemaTypeNames<'_>,
) -> String {
    if additional == "any" {
        return additional;
    }
    let nullable_additional = additional.strip_suffix(" | null").map(str::to_string);
    let mut parts = vec![additional];
    for (_, ts) in fields {
        if !parts.contains(ts) && nullable_additional.as_ref() != Some(ts) {
            parts.push(ts.clone());
            schema_types.widened.set(true);
        }
    }
    if fields.iter().any(|(optional, _)| *optional) {
        parts.push("undefined".into());
    }
    parts.join(" | ")
}

fn schema_to_ts(
    schema: &SchemaNode,
    schema_types: &SchemaTypeNames<'_>,
    strip_readonly: bool,
) -> Result<String> {
    let schemas = schema_types.schemas;
    match schema {
        SchemaNode::Ref { name } => {
            if strip_readonly
                && let Some((name, resolved)) = schemas.get_key_value(name)
                && ref_should_expand_for_strip_readonly(resolved)
                && !schema_types.is_expanding(name)
            {
                let frame = Expanding {
                    name,
                    outer: schema_types.expanding,
                };
                let inner = SchemaTypeNames {
                    expanding: Some(&frame),
                    ..schema_types.clone()
                };
                let widened = schema_types.widened.get();
                let expanded = schema_to_ts(resolved, &inner, true);
                schema_types.widened.set(widened);
                return expanded;
            }
            Ok(nullable_type(
                &schema_types.render_ref(name),
                schema_types.reference_adds_null(name),
            ))
        }
        SchemaNode::Primitive {
            primitive: PrimitiveKind::String,
            format: Some(format),
            nullable,
            ..
        } if schema_types.binary_as_blob && format == "binary" => {
            Ok(nullable_type("Blob", *nullable))
        }
        SchemaNode::Primitive {
            primitive,
            nullable,
            ..
        } => {
            let base = match primitive {
                PrimitiveKind::String => "string",
                PrimitiveKind::Number | PrimitiveKind::Integer => "number",
                PrimitiveKind::Boolean => "boolean",
                PrimitiveKind::Null => "null",
            };
            Ok(nullable_type(base, *nullable))
        }
        SchemaNode::Array {
            items, nullable, ..
        } => {
            let inner = schema_to_ts(items, schema_types, strip_readonly)?;
            let shape = item_shape(items, schema_types, strip_readonly);
            let array_ty = match shape {
                ArrayItemShape::UnionOrIntersection => format!("({inner})[]"),
                ArrayItemShape::Plain => format!("{inner}[]"),
            };
            Ok(nullable_type(&array_ty, *nullable))
        }
        SchemaNode::Object {
            properties,
            required,
            readonly_properties,
            writeonly_properties: _,
            additional_properties,
            nullable,
            ..
        } => {
            if properties.is_empty() {
                if let Some(additional) = additional_properties {
                    match additional.as_ref() {
                        SchemaNode::Unknown { .. } => {
                            return Ok(nullable_type("any", *nullable));
                        }
                        other => {
                            let ts = schema_to_ts(other, schema_types, strip_readonly)?;
                            return Ok(nullable_type(&format!("Record<string, {ts}>"), *nullable));
                        }
                    }
                }
                return Ok(nullable_type("any", *nullable));
            }
            let body = object_body(
                properties,
                required,
                readonly_properties,
                additional_properties.as_deref(),
                schema_types,
                strip_readonly,
            )?;
            Ok(nullable_type(&body, *nullable))
        }
        SchemaNode::Enum {
            values, nullable, ..
        } => {
            let parts: Vec<String> = values
                .iter()
                .map(|v| match v {
                    EnumValue::String(s) => quote(s),
                    EnumValue::Number(n) => n.to_string(),
                    EnumValue::Bool(b) => b.to_string(),
                    EnumValue::Null => "null".into(),
                })
                .collect();
            let union = if parts.is_empty() {
                "never".into()
            } else {
                parts.join(" | ")
            };
            Ok(nullable_type(&union, *nullable))
        }
        SchemaNode::AllOf { items, nullable } => {
            if items.len() == 1 {
                let ts = schema_to_ts(&items[0], schema_types, strip_readonly)?;
                return Ok(nullable_type(&ts, *nullable));
            }
            let merged = merge_adjacent_allof_objects(items);
            let parts = merged
                .iter()
                .map(|i| {
                    let ts = schema_to_ts(i, schema_types, strip_readonly)?;
                    Ok(match item_shape(i, schema_types, strip_readonly) {
                        ArrayItemShape::UnionOrIntersection => format!("({ts})"),
                        ArrayItemShape::Plain => ts,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(nullable_type(&parts.join(" & "), *nullable))
        }
        SchemaNode::OneOf {
            items,
            nullable,
            discriminator,
        }
        | SchemaNode::AnyOf {
            items,
            nullable,
            discriminator,
        } => {
            let mut saw_null = *nullable;
            let non_null: Vec<&SchemaNode> = items
                .iter()
                .filter(|i| {
                    if is_null_schema(i) {
                        saw_null = true;
                        false
                    } else {
                        true
                    }
                })
                .collect();
            if non_null.is_empty() {
                return Ok(if saw_null {
                    "null".into()
                } else {
                    "never".into()
                });
            }
            let parts = discriminated_union_parts(
                &non_null,
                discriminator.as_ref(),
                schema_types,
                strip_readonly,
            )?;
            Ok(nullable_type(&parts.join(" | "), saw_null))
        }
        SchemaNode::Unknown { .. } => Ok("any".into()),
    }
}

fn prop_schema_description(schema: &SchemaNode) -> Option<&str> {
    match schema {
        SchemaNode::Object { description, .. }
        | SchemaNode::Array { description, .. }
        | SchemaNode::Enum { description, .. }
        | SchemaNode::Primitive { description, .. }
        | SchemaNode::Unknown { description } => description.as_deref(),
        _ => None,
    }
}

fn is_null_schema(schema: &SchemaNode) -> bool {
    matches!(
        schema,
        SchemaNode::Primitive {
            primitive: PrimitiveKind::Null,
            ..
        }
    )
}

fn ref_should_expand_for_strip_readonly(resolved: &SchemaNode) -> bool {
    match resolved {
        SchemaNode::Object { .. }
        | SchemaNode::AllOf { .. }
        | SchemaNode::OneOf { .. }
        | SchemaNode::AnyOf { .. }
        | SchemaNode::Array { .. } => true,
        SchemaNode::Enum { .. }
        | SchemaNode::Primitive { .. }
        | SchemaNode::Unknown { .. }
        | SchemaNode::Ref { .. } => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArrayItemShape {
    UnionOrIntersection,
    Plain,
}

fn item_shape(
    item: &SchemaNode,
    schema_types: &SchemaTypeNames<'_>,
    strip_readonly: bool,
) -> ArrayItemShape {
    match item {
        SchemaNode::Ref { name } if schema_types.reference_adds_null(name) => {
            ArrayItemShape::UnionOrIntersection
        }
        _ => array_item_shape(item, strip_readonly, schema_types.schemas),
    }
}

fn array_item_shape(
    item: &SchemaNode,
    strip_readonly: bool,
    schemas: &IndexMap<String, SchemaNode>,
) -> ArrayItemShape {
    let resolved = if strip_readonly {
        match item {
            SchemaNode::Ref { name } => match schemas.get(name) {
                Some(r) if ref_should_expand_for_strip_readonly(r) => r,
                _ => item,
            },
            other => other,
        }
    } else {
        item
    };
    match resolved {
        SchemaNode::OneOf { .. } | SchemaNode::AnyOf { .. } | SchemaNode::AllOf { .. } => {
            ArrayItemShape::UnionOrIntersection
        }
        SchemaNode::Object { nullable: true, .. }
        | SchemaNode::Array { nullable: true, .. }
        | SchemaNode::Enum { nullable: true, .. }
        | SchemaNode::Primitive { nullable: true, .. } => ArrayItemShape::UnionOrIntersection,
        SchemaNode::Enum { values, .. }
            if values.len() > 1 || values.iter().any(|v| matches!(v, EnumValue::Null)) =>
        {
            ArrayItemShape::UnionOrIntersection
        }
        _ => ArrayItemShape::Plain,
    }
}

fn discriminated_union_parts(
    items: &[&SchemaNode],
    discriminator: Option<&Discriminator>,
    schema_types: &SchemaTypeNames<'_>,
    strip_readonly: bool,
) -> Result<Vec<String>> {
    items
        .iter()
        .map(|item| {
            let base = schema_to_ts(item, schema_types, strip_readonly)?;
            let Some(disc) = discriminator else {
                return Ok(base);
            };
            let values = match MemberTag::of(discriminator, item, schema_types.schemas) {
                MemberTag::Free => return Ok(base),
                MemberTag::Narrow(values) | MemberTag::Conflict(values) => values,
            };
            let tag = schema_types.tag_type(item, &disc.property_name, &values);
            Ok(format!(
                "({base} & {{ {}: {tag} }})",
                property_key(&disc.property_name)
            ))
        })
        .collect()
}

fn merge_adjacent_allof_objects(items: &[SchemaNode]) -> Vec<SchemaNode> {
    let mut out: Vec<SchemaNode> = Vec::new();
    for item in items {
        match (out.last_mut(), item) {
            (
                Some(SchemaNode::Object {
                    properties: left_props,
                    required: left_req,
                    readonly_properties: left_ro,
                    writeonly_properties: left_wo,
                    additional_properties: left_ap,
                    nullable: left_null,
                    description: left_desc,
                }),
                SchemaNode::Object {
                    properties: right_props,
                    required: right_req,
                    readonly_properties: right_ro,
                    writeonly_properties: right_wo,
                    additional_properties: right_ap,
                    nullable: right_null,
                    description: right_desc,
                },
            ) => {
                for (k, v) in right_props {
                    left_props.insert(k.clone(), v.clone());
                }
                for r in right_req {
                    if !left_req.iter().any(|x| x == r) {
                        left_req.push(r.clone());
                    }
                }
                for r in right_ro {
                    if !left_ro.iter().any(|x| x == r) {
                        left_ro.push(r.clone());
                    }
                }
                for w in right_wo {
                    if !left_wo.iter().any(|x| x == w) {
                        left_wo.push(w.clone());
                    }
                }
                if left_ap.is_none() {
                    *left_ap = right_ap.clone();
                }
                *left_null = *left_null && *right_null;
                if left_desc.is_none() {
                    *left_desc = right_desc.clone();
                }
            }
            _ => out.push(item.clone()),
        }
    }
    out
}

fn nullable_type(base: &str, nullable: bool) -> String {
    if !nullable {
        return base.to_string();
    }
    let function_type = base.contains("=>");
    if function_type {
        format!("({base}) | null")
    } else {
        format!("{base} | null")
    }
}

fn compact_blank_lines(input: &str) -> String {
    input
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}
