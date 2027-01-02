use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};

use schemars::JsonSchema;
use serde::Deserialize;
use specmint::adapter::{
    Discriminator, EnumValue, MediaContent, MediaType, MemberTag, OperationNode, ParameterLocation,
    ParameterNode, ParsedSpec, PrimitiveKind, SchemaMap, SchemaNode, declared_property,
    object_allows_null,
};

use specmint::config::{
    CaseStyle, Config, Mapped, OutputConfig, OverrideKind, OverrideMatch, PluginOutput, TypeMapping,
};
use specmint::cycles::{build_ref_graph, find_circular_names};
use specmint::error::Result;
use specmint::naming::{
    Declaration, Naming, Override, OverrideSet, Scope, Slot, distinct_names, is_identifier_name,
    object_key, prefix_integer_key, property_key, quote, to_case,
};
use specmint::plugin::{OutputFile, Plugin, PluginContext};
use specmint::write::check_file_path;

mod shape;

pub use shape::{ArrayForm, EnumMember, ObjectField, ObjectType, TaggedType, TsType};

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
    #[serde(default)]
    pub optional_type: OptionalType,
    #[serde(default)]
    pub array_type: ArrayType,
    #[serde(default)]
    pub operations: OperationsMode,
    #[serde(default = "default_true")]
    pub strip_readonly: bool,
    #[serde(default = "default_true")]
    pub compact: bool,
    #[serde(default)]
    pub overrides: Vec<TsOverride>,
    #[serde(skip)]
    #[schemars(skip)]
    pub mapping: TypeMapping,
}

#[derive(Debug, Clone, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EnumOptions {
    #[serde(rename = "type", default = "default_enum_style")]
    pub style: EnumStyle,
    #[serde(default)]
    pub const_casing: Option<ConstCasing>,
    #[serde(default)]
    pub type_suffix: Option<String>,
    #[serde(default)]
    pub key_casing: Option<KeyCasing>,
}

impl Default for EnumOptions {
    fn default() -> Self {
        Self {
            style: default_enum_style(),
            const_casing: None,
            type_suffix: None,
            key_casing: None,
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
    ConstEnum,
    Literal,
    InlineLiteral,
    AsConst,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnumOption {
    ConstCasing,
    TypeSuffix,
    KeyCasing,
}

impl EnumOption {
    const ALL: [Self; 3] = [Self::ConstCasing, Self::TypeSuffix, Self::KeyCasing];

    fn name(self) -> &'static str {
        match self {
            Self::ConstCasing => "constCasing",
            Self::TypeSuffix => "typeSuffix",
            Self::KeyCasing => "keyCasing",
        }
    }

    fn writes(self) -> &'static str {
        match self {
            Self::ConstCasing => "`as const` object",
            Self::TypeSuffix => "separate key type",
            Self::KeyCasing => "enum keys",
        }
    }

    fn is_set(self, options: &EnumOptions) -> bool {
        match self {
            Self::ConstCasing => options.const_casing.is_some(),
            Self::TypeSuffix => options.type_suffix.is_some(),
            Self::KeyCasing => options.key_casing.is_some(),
        }
    }
}

impl EnumStyle {
    fn writes_ts_enum(self) -> bool {
        matches!(self, Self::Enum | Self::ConstEnum)
    }

    fn applies(self, option: EnumOption) -> bool {
        match option {
            EnumOption::ConstCasing | EnumOption::TypeSuffix => self == Self::AsConst,
            EnumOption::KeyCasing => self == Self::AsConst || self.writes_ts_enum(),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enum => "enum",
            Self::ConstEnum => "constEnum",
            Self::Literal => "literal",
            Self::InlineLiteral => "inlineLiteral",
            Self::AsConst => "asConst",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum ConstCasing {
    #[default]
    CamelCase,
    PascalCase,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum KeyCasing {
    ScreamingSnakeCase,
    SnakeCase,
    PascalCase,
    CamelCase,
    None,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum OptionalType {
    #[default]
    QuestionToken,
    Undefined,
    QuestionTokenAndUndefined,
}

impl OptionalType {
    fn field(self, key: &str, ts: &str, optional: bool) -> String {
        match (optional, self) {
            (false, _) => format!("{key}: {ts}"),
            (true, Self::QuestionToken) => format!("{key}?: {ts}"),
            (true, Self::Undefined) => format!("{key}: {}", with_undefined(ts)),
            (true, Self::QuestionTokenAndUndefined) => format!("{key}?: {}", with_undefined(ts)),
        }
    }

    fn option_field(self, key: &str, ts: &str, optional: bool) -> String {
        match self {
            Self::Undefined => Self::QuestionTokenAndUndefined.field(key, ts, optional),
            other => other.field(key, ts, optional),
        }
    }
}

fn with_undefined(ts: &str) -> String {
    if ts == "never" {
        return "undefined".to_string();
    }
    if ts.ends_with("| undefined") || ts == "undefined" || ts == "any" || ts == "unknown" {
        return ts.to_string();
    }
    let ts = if ts.contains("=>") {
        format!("({ts})")
    } else {
        ts.to_string()
    };
    format!("{ts} | undefined")
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum ArrayType {
    #[default]
    Array,
    Generic,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum OperationsMode {
    #[default]
    Export,
    Inline,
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
    enum_options: EnumOptions,
    syntax: ObjectSyntax,
    optional: OptionalType,
    array: ArrayType,
    operations: OperationsMode,
    overrides: OverrideSet<TsOverride>,
    mapping: TypeMapping,
}

impl TypeStyles {
    pub fn mapping(&self) -> TypeMapping {
        self.mapping
    }

    pub fn enum_style(&self, schema_name: &str) -> EnumStyle {
        self.overrides
            .matching(OverrideKind::SchemaName, schema_name)
            .find_map(|ovr| ovr.enum_options.and_then(|e| e.style))
            .unwrap_or(self.enum_options.style)
    }

    pub fn syntax(&self, schema_name: &str) -> ObjectSyntax {
        self.overrides
            .matching(OverrideKind::SchemaName, schema_name)
            .find_map(|ovr| ovr.syntax_type)
            .unwrap_or(self.syntax)
    }

    pub fn operations(&self) -> OperationsMode {
        self.operations
    }

    pub fn inlines_enums(&self) -> bool {
        self.operations == OperationsMode::Inline
            || self.enum_options.style == EnumStyle::InlineLiteral
    }

    pub fn enum_object_name(&self, naming: &Naming, type_name: &str) -> String {
        match self.enum_options.const_casing.unwrap_or_default() {
            ConstCasing::CamelCase => naming.enum_object_name(type_name),
            ConstCasing::PascalCase => type_name.to_string(),
        }
    }

    pub fn enum_key_type_name(&self, type_name: &str) -> String {
        let suffix = self
            .enum_options
            .type_suffix
            .as_deref()
            .unwrap_or(AS_CONST_TYPE_SUFFIX);
        format!("{type_name}{suffix}")
    }

    fn as_const_names(&self, naming: &Naming, type_name: &str) -> Vec<String> {
        let object = self.enum_object_name(naming, type_name);
        let key_type = self.enum_key_type_name(type_name);
        if object == key_type {
            vec![object]
        } else {
            vec![object, key_type]
        }
    }

    pub fn enum_members(
        &self,
        naming: &Naming,
        schema_name: &str,
        type_name: &str,
        values: &[EnumValue],
    ) -> Vec<String> {
        let cased = |casing| {
            cased_enum_keys(
                values,
                casing,
                Some(type_name),
                &[PROTOTYPE_KEY],
                property_key,
            )
        };
        match self.enum_options.key_casing {
            Some(casing) => cased(casing),
            None => naming
                .enum_members(schema_name, type_name, values)
                .unwrap_or_else(|| cased(KeyCasing::None)),
        }
    }

    fn as_const_keys(&self, values: &[EnumValue]) -> Vec<String> {
        cased_enum_keys(
            values,
            self.enum_options.key_casing.unwrap_or(KeyCasing::None),
            None,
            &[],
            object_key,
        )
    }

    fn const_enum(&self, schema_name: Option<&str>) -> bool {
        let style = match schema_name {
            Some(name) => self.enum_style(name),
            None => self.enum_options.style,
        };
        style == EnumStyle::ConstEnum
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
        let fell_back = wanted.writes_ts_enum() && !fits_ts_enum(values);
        let shape = match wanted {
            _ if fell_back && *is_const => EnumShape::LiteralType,
            _ if fell_back => EnumShape::AsConstObject,
            EnumStyle::Enum | EnumStyle::ConstEnum => EnumShape::TsEnum,
            EnumStyle::AsConst if !is_const => EnumShape::AsConstObject,
            EnumStyle::AsConst | EnumStyle::Literal | EnumStyle::InlineLiteral => {
                EnumShape::LiteralType
            }
        };
        Some(EnumDecision { shape, fell_back })
    }

    pub fn inline_enum_shape(&self, values: &[EnumValue]) -> EnumShape {
        self.inline_enum_decision(values).shape
    }

    pub fn inline_enum_decision(&self, values: &[EnumValue]) -> EnumDecision {
        let fits = fits_ts_enum(values);
        let (shape, fell_back) = match self.enum_options.style {
            EnumStyle::Enum | EnumStyle::ConstEnum if fits => (EnumShape::TsEnum, false),
            EnumStyle::Enum | EnumStyle::ConstEnum => (EnumShape::AsConstObject, true),
            EnumStyle::Literal | EnumStyle::InlineLiteral => (EnumShape::LiteralType, false),
            EnumStyle::AsConst => (EnumShape::AsConstObject, false),
        };
        EnumDecision { shape, fell_back }
    }

    fn ignored_enum_options(&self, fallbacks: &[EnumFallback]) -> Vec<EnumOption> {
        let as_const_fallback = fallbacks
            .iter()
            .any(|fallback| fallback.shape == EnumShape::AsConstObject)
            .then_some(EnumStyle::AsConst);
        let written: Vec<EnumStyle> = self
            .overrides
            .iter()
            .filter_map(|ovr| ovr.enum_options.and_then(|e| e.style))
            .chain([self.enum_options.style])
            .chain(as_const_fallback)
            .collect();
        EnumOption::ALL
            .into_iter()
            .filter(|option| option.is_set(&self.enum_options))
            .filter(|option| !written.iter().any(|style| style.applies(*option)))
            .collect()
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
        let operations = OperationTypes::new(naming, spec);
        for op_names in operations.iter().filter(|_| !self.inlines_enums()) {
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

const PROTOTYPE_KEY: &str = "__proto__";

fn cased_enum_keys(
    values: &[EnumValue],
    casing: KeyCasing,
    enum_type: Option<&str>,
    reserved: &[&str],
    write_key: fn(&str) -> String,
) -> Vec<String> {
    let bases = values.iter().map(|value| {
        let raw = match value {
            EnumValue::String(s) => s.clone(),
            EnumValue::Number(n) => n.to_string(),
            EnumValue::Bool(b) => b.to_string(),
            EnumValue::Null => "null".to_string(),
        };
        let numeric = is_numeric(&raw);
        let raw = match enum_type {
            Some(type_name) => prefix_integer_key(type_name, &raw),
            None => raw,
        };
        let cased = match casing {
            KeyCasing::None => raw.clone(),
            KeyCasing::ScreamingSnakeCase => {
                cased_segments(&raw, numeric, CaseStyle::SnakeCase).to_uppercase()
            }
            KeyCasing::SnakeCase => cased_segments(&raw, numeric, CaseStyle::SnakeCase),
            KeyCasing::PascalCase => cased_segments(&raw, numeric, CaseStyle::PascalCase),
            KeyCasing::CamelCase => cased_segments(&raw, numeric, CaseStyle::CamelCase),
        };
        if cased.is_empty() { raw } else { cased }
    });
    distinct_names(bases, reserved)
        .iter()
        .map(|name| write_key(name))
        .collect()
}

fn is_numeric(raw: &str) -> bool {
    let dotted_digits = raw
        .split('.')
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    dotted_digits || raw.parse::<f64>().is_ok_and(f64::is_finite)
}

fn cased_segments(raw: &str, numeric: bool, style: CaseStyle) -> String {
    if !numeric {
        return to_case(raw, style);
    }
    raw.replace('-', "minus_")
        .replace('+', "plus_")
        .replace("eminus_", "e_minus_")
        .replace("eplus_", "e_plus_")
        .split('.')
        .map(|segment| to_case(segment, style))
        .collect::<Vec<_>>()
        .join("_")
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
    namespace: Option<&'a str>,
    ref_renderer: Option<&'a dyn Fn(&str) -> String>,
    binary_as_blob: bool,
    expanding: Option<&'a Expanding<'a>>,
    widened: Rc<Cell<bool>>,
    used_refs: Option<Rc<RefCell<IndexSet<String>>>>,
    local_enum: Option<(&'a str, &'a TsType)>,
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
            namespace: None,
            ref_renderer: None,
            binary_as_blob: false,
            expanding: None,
            widened: Rc::default(),
            used_refs: None,
            local_enum: None,
        }
    }

    pub fn in_namespace(mut self, namespace: Option<&'a str>) -> Self {
        self.namespace = namespace;
        self
    }

    fn qualified(&self, type_name: String) -> String {
        qualified(self.namespace, type_name)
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

    pub fn mapping(&self) -> TypeMapping {
        self.styles.mapping
    }

    pub fn with_ref_renderer(mut self, renderer: &'a dyn Fn(&str) -> String) -> Self {
        self.ref_renderer = Some(renderer);
        self
    }

    pub fn type_expression(&self, schema: &SchemaNode) -> Result<String> {
        schema_to_ts(schema, self, false)
    }

    pub fn type_of(&self, schema: &SchemaNode) -> Result<TsType> {
        schema_to_type(schema, self, false)
    }

    pub fn declaration_of(&self, schema_name: &str) -> Result<Option<TsType>> {
        let Some(schema) = self.schemas.get(schema_name) else {
            return Ok(None);
        };
        let type_name = self.naming.schema_type_name(schema_name);
        let ty = match (schema, self.styles.enum_shape(schema_name, schema)) {
            (SchemaNode::Enum { values, .. }, Some(EnumShape::TsEnum)) => {
                let members =
                    self.styles
                        .enum_members(self.naming, schema_name, &type_name, values);
                enum_union(
                    &self.qualified(type_name),
                    Some(schema_name),
                    values,
                    &members,
                )
            }
            (SchemaNode::Enum { values, .. }, Some(EnumShape::AsConstObject)) => {
                literal_union(values)
            }
            (
                SchemaNode::Object {
                    nullable: false, ..
                },
                _,
            ) if self.styles.syntax(schema_name) == ObjectSyntax::Interface => {
                TsType::Object(Box::new(object_interface_type(schema, self, false)?))
            }
            _ => schema_to_type(schema, self, false)?,
        };
        Ok(Some(ty))
    }

    pub fn print(&self, ty: &TsType) -> String {
        ty.print(self.styles.optional)
    }

    fn record_ref(&self, schema_name: &str) {
        if let Some(used) = &self.used_refs {
            used.borrow_mut().insert(schema_name.to_string());
        }
    }

    fn render_ref(&self, schema_name: &str) -> String {
        self.record_ref(schema_name);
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
        self.qualified(
            if self.enum_shape(schema_name) == Some(EnumShape::AsConstObject) {
                self.styles.enum_key_type_name(&declared)
            } else {
                declared
            },
        )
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
        self.record_ref(schema_name);
        let type_name = self.naming.schema_type_name(schema_name);
        let member = self
            .styles
            .enum_members(self.naming, schema_name, &type_name, values)
            .swap_remove(position);
        Some(member_expression(&self.qualified(type_name), &member))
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
            optional_type: OptionalType::default(),
            array_type: ArrayType::default(),
            operations: OperationsMode::default(),
            strip_readonly: true,
            compact: true,
            overrides: Vec::new(),
            mapping: TypeMapping::default(),
        }
    }
}

impl TsOptions {
    pub fn from_config(config: &Config) -> Result<Self> {
        let options: Self = config.plugins.section_or_default(TsPlugin.name())?;
        check_file_path(TsPlugin.name(), &options.output.path)?;
        Ok(Self {
            mapping: config.adapter.type_mapping(),
            ..options
        })
    }

    pub fn styles(&self) -> Result<TypeStyles> {
        if let Some(suffix) = &self.enum_options.type_suffix
            && !suffix.is_empty()
            && !is_identifier_name(&format!("A{suffix}"))
        {
            return Err(specmint::error::Error::config(format!(
                "plugins.ts.enum.typeSuffix `{suffix}` would not give a valid type name; use letters, digits, `_` or `$`"
            )));
        }
        Ok(TypeStyles {
            enum_options: self.enum_options.clone(),
            syntax: self.syntax_type,
            optional: self.optional_type,
            array: self.array_type,
            operations: self.operations,
            overrides: OverrideSet::for_kind(
                self.overrides.clone(),
                OverrideKind::SchemaName,
                "plugins.ts.overrides",
            )?,
            mapping: self.mapping,
        })
    }

    pub fn import_path(&self, output: &OutputConfig, from_file: &str) -> String {
        specmint::write::import_between(output, from_file, &self.output.path)
    }
}

const TYPES_NAMESPACE: &str = "types";

impl TsOptions {
    pub fn type_namespace(
        &self,
        declared: impl FnOnce() -> Result<Vec<Declaration>>,
    ) -> Result<Option<String>> {
        if self.operations == OperationsMode::Export {
            return Ok(None);
        }
        let taken: HashSet<String> = declared()?.into_iter().map(|found| found.name).collect();
        let numbered = (2..).map(|number| format!("{TYPES_NAMESPACE}_{number}"));
        Ok(std::iter::once(TYPES_NAMESPACE.to_string())
            .chain(numbered)
            .find(|name| !taken.contains(name)))
    }
}

fn qualified(namespace: Option<&str>, type_name: String) -> String {
    match namespace {
        Some(namespace) => format!("{namespace}.{type_name}"),
        None => type_name,
    }
}

pub struct OperationTypes<'a> {
    operations: Vec<OperationTypeNames<'a>>,
    namespace: Option<String>,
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
        Self {
            operations,
            namespace: None,
        }
    }

    pub fn in_namespace(mut self, namespace: Option<String>) -> Self {
        for operation in &mut self.operations {
            operation.qualify_components(namespace.as_deref());
        }
        self.namespace = namespace;
        self
    }

    pub fn namespace(&self) -> Option<&str> {
        self.namespace.as_deref()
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

impl TypeName {
    pub fn reused_component(&self) -> Option<&str> {
        match &self.slot {
            Slot::Schema(name) => Some(name),
            Slot::Reserved | Slot::Operation { .. } | Slot::OperationTag { .. } => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Declares {
    Type,
    InlineEnum,
}

struct Allocator<'n> {
    naming: &'n Naming,
    schemas: &'n SchemaMap,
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

    fn declare_or_reuse(
        &mut self,
        part: String,
        base: String,
        shape: Option<BodyShape<'_>>,
        direction: Direction,
    ) -> TypeName {
        match shape.and_then(|shape| self.component_named(&base, shape, direction)) {
            Some(component) => TypeName {
                name: base,
                base: self.naming.schema_value_base(component),
                dedupe: self.naming.schema_dedupe_suffix(component),
                slot: Slot::Schema(component.to_string()),
            },
            None => self.declare(part, base, Declares::Type),
        }
    }

    fn component_named<'s>(
        &self,
        base: &str,
        shape: BodyShape<'s>,
        direction: Direction,
    ) -> Option<&'s str> {
        let BodyShape::Schema(SchemaNode::Ref { name }) = shape else {
            return None;
        };
        let component = self.schemas.get(name)?;
        let same_type = self.naming.schema_type_name(name) == base
            && !matches!(component, SchemaNode::Enum { .. })
            && (direction == Direction::Response || !reaches_read_only(name, self.schemas));
        same_type.then_some(name)
    }

    fn assign_enum(&mut self, part: String, base: String) -> String {
        self.declare(part, base, Declares::InlineEnum).name
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Request,
    Response,
}

struct ParamGroup {
    location: ParameterLocation,
    name: String,
    type_name: TypeName,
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
    blob: bool,
    headers: Option<ResponseHeaders<'a>>,
}

#[derive(Clone, Copy)]
pub enum BodyShape<'a> {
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
    type_name: TypeName,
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
            schemas,
            index,
            declared: Vec::new(),
        };
        let base = naming.operation_type_base(&operation.operation_id);
        let mut param_groups = Vec::new();
        for location in ParameterLocation::ALL {
            let params: Vec<_> = operation
                .parameters
                .iter()
                .filter(|p| p.location == location)
                .collect();
            if params.is_empty() {
                continue;
            }
            let suffix = location.group_word();
            let kind = format!("{} parameter", location.options_key());
            let type_name = taken.declare(
                format!("{kind} type"),
                format!("{base}{suffix}"),
                Declares::Type,
            );
            let name = type_name.name.clone();
            let enums = param_enum_names(&name, &kind, params.iter().copied(), &mut taken);
            param_groups.push(ParamGroup {
                location,
                required: params_required(location, params.iter().copied()),
                name,
                type_name,
                enums,
            });
        }
        let named_statuses = operation
            .responses
            .iter()
            .map(|(code, schema)| {
                let schema = returned_schema(operation, code, schema);
                let single = operation
                    .response_content
                    .get(code)
                    .is_some_and(|contents| contents.len() == 1);
                let type_name = taken.declare_or_reuse(
                    format!("status {code} response type"),
                    format!("{base}Status{}", naming.status_code_name(code)),
                    returned_shape(operation, code, schema).filter(|_| single),
                    Direction::Response,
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
                let shape = match operation.request_content.as_slice() {
                    [content] => Some(request_body_shape(content)),
                    _ => None,
                };
                taken.declare_or_reuse(
                    "request body type".to_string(),
                    format!("{base}Body"),
                    shape,
                    Direction::Request,
                )
            });
        let success_alias = operation
            .responses
            .iter()
            .find(|(code, _)| code.starts_with('2'))
            .map(|(code, schema)| returned_schema(operation, code, schema))
            .filter(|schema| {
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
                content_variants(
                    entries,
                    (&type_name.name, &part_of),
                    Direction::Response,
                    &mut taken,
                )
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
                let type_name = taken.declare(
                    format!("status {code} headers type"),
                    format!("{base}Status{}Headers", naming.status_code_name(code)),
                    Declares::Type,
                );
                let name = type_name.name.clone();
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
                        type_name,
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
                    blob: matches!(
                        returned_shape(operation, code, &operation.responses[code]),
                        Some(BodyShape::Blob)
                    ),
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
                Direction::Request,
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

    fn dependencies(&self, name: &str) -> Vec<&str> {
        if name == self.options.name {
            let body: Vec<&str> = if self.body_variants.is_empty() {
                self.body().into_iter().collect()
            } else {
                self.body_variants.iter().map(|v| v.name.as_str()).collect()
            };
            return self
                .param_groups
                .iter()
                .map(|group| group.name.as_str())
                .chain(body)
                .collect();
        }
        if name == self.responses.name {
            return self
                .statuses
                .iter()
                .flat_map(|status| {
                    if status.variants.is_empty() {
                        vec![status.name.as_str()]
                    } else {
                        status.variants.iter().map(|v| v.name.as_str()).collect()
                    }
                })
                .collect();
        }
        if self.success_alias() == Some(name) {
            return self
                .success_status()
                .and_then(|code| self.status_type(code))
                .into_iter()
                .collect();
        }
        self.statuses
            .iter()
            .filter_map(|status| status.headers.as_ref())
            .filter(|headers| headers.group.name == name)
            .filter_map(|headers| headers.alias_of.as_deref())
            .collect()
    }

    fn qualify_components(&mut self, namespace: Option<&str>) {
        let qualify = |type_name: &mut TypeName| {
            if type_name.reused_component().is_some() {
                type_name.name = qualified(namespace, std::mem::take(&mut type_name.name));
            }
        };
        for status in &mut self.statuses {
            qualify(&mut status.type_name);
            status.name.clone_from(&status.type_name.name);
        }
        for variant in self
            .statuses
            .iter_mut()
            .flat_map(|status| &mut status.variants)
            .chain(&mut self.body_variants)
        {
            qualify(&mut variant.type_name);
            variant.name.clone_from(&variant.type_name.name);
        }
        if let Some(body) = &mut self.body {
            qualify(body);
        }
    }

    fn reused(&self) -> impl Iterator<Item = &TypeName> {
        let variants = self
            .statuses
            .iter()
            .flat_map(|status| &status.variants)
            .chain(&self.body_variants)
            .map(|variant| &variant.type_name);
        self.statuses
            .iter()
            .map(|status| &status.type_name)
            .chain(&self.body)
            .chain(variants)
            .filter(|type_name| type_name.reused_component().is_some())
    }

    fn closure(&self, wanted: &IndexSet<String>) -> IndexSet<String> {
        let mut keep = IndexSet::new();
        let mut pending: Vec<&str> = self
            .declared
            .iter()
            .filter(|(type_name, declares)| {
                *declares == Declares::Type && wanted.contains(&type_name.name)
            })
            .map(|(type_name, _)| type_name.name.as_str())
            .collect();
        while let Some(name) = pending.pop() {
            if keep.insert(name.to_string()) {
                pending.extend(self.dependencies(name));
            }
        }
        keep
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

    pub fn parameter_enum(
        &self,
        location: ParameterLocation,
        parameter: &str,
    ) -> Option<&TypeName> {
        let name = self.param_group(location)?.enums.get(parameter)?;
        self.declared
            .iter()
            .map(|(type_name, _)| type_name)
            .find(|type_name| &type_name.name == name)
    }

    pub fn parameter_type(
        &self,
        location: ParameterLocation,
        parameter: &ParameterNode,
        schema_types: &SchemaTypeNames<'_>,
    ) -> Result<Option<TsType>> {
        let inline_enums = schema_types.styles.inlines_enums();
        self.param_group(location)
            .map(|group| parameter_type(group, parameter, schema_types, inline_enums))
            .transpose()
    }

    pub fn response_members(
        &self,
        code: &str,
        schema_types: &SchemaTypeNames<'_>,
    ) -> Result<Vec<(String, TsType)>> {
        let Some(status) = self.statuses.iter().find(|status| status.code == code) else {
            return Ok(Vec::new());
        };
        let reused = |type_name: &TypeName| {
            type_name.reused_component().map(|component| {
                let ty = TsType::Reference {
                    printed: type_name.name.clone(),
                    target: component.to_string(),
                };
                (type_name.name.clone(), ty)
            })
        };
        if !status.variants.is_empty() {
            return status
                .variants
                .iter()
                .map(|variant| match reused(&variant.type_name) {
                    Some(member) => Ok(member),
                    None => Ok((
                        variant.name.clone(),
                        variant_type(variant.shape, schema_types, None)?,
                    )),
                })
                .collect();
        }
        if let Some(member) = reused(&status.type_name) {
            return Ok(vec![member]);
        }
        let error_code = match (
            collect_error_code_values(status.schema),
            &status.error_code,
            schema_types.styles.inlines_enums(),
        ) {
            (Some(values), Some(name), false) => {
                Some(inline_enum_type(name, &values, schema_types))
            }
            _ => None,
        };
        let ty = status_type(
            status,
            schema_types,
            error_code
                .as_ref()
                .map(|(reference, ty)| (reference.as_str(), ty)),
        )?;
        Ok(vec![(status.name.clone(), ty)])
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

    pub fn params_name(&self, location: ParameterLocation) -> Option<&TypeName> {
        self.param_group(location).map(|group| &group.type_name)
    }

    pub fn status_variants(
        &self,
        code: &str,
    ) -> impl Iterator<Item = (&'a str, &TypeName, BodyShape<'a>)> + '_ {
        self.statuses
            .iter()
            .find(|status| status.code == code)
            .into_iter()
            .flat_map(|status| &status.variants)
            .map(|variant| (variant.content_type, &variant.type_name, variant.shape))
    }

    pub fn body_variants(&self) -> impl Iterator<Item = (&'a str, &TypeName, BodyShape<'a>)> + '_ {
        self.body_variants
            .iter()
            .map(|variant| (variant.content_type, &variant.type_name, variant.shape))
    }

    pub fn is_blob_status(&self, code: &str) -> bool {
        self.statuses
            .iter()
            .any(|status| status.code == code && status.blob)
    }

    pub fn may_be_blob(&self, code: &str) -> bool {
        self.is_blob_status(code)
            || self
                .status_variants(code)
                .any(|(_, _, shape)| matches!(shape, BodyShape::Blob))
    }

    pub fn status_value_name(&self, code: &str) -> Option<&TypeName> {
        let status = self.statuses.iter().find(|status| status.code == code)?;
        let default = self.operation.status_content(code);
        let variant = status.variants.iter().find(|variant| {
            default.is_some_and(|content| content.content_type == variant.content_type)
        });
        Some(variant.map_or(&status.type_name, |variant| &variant.type_name))
    }

    pub fn success_value_name(&self) -> Option<&TypeName> {
        let code = self.success_status()?;
        match self.status_variants(code).next() {
            Some(_) => self.status_value_name(code),
            None => self.success_alias_name(),
        }
    }

    pub fn response_headers_name(&self, code: &str) -> Option<ResponseHeadersName<'_, 'a>> {
        let headers = self
            .statuses
            .iter()
            .find(|status| status.code == code)?
            .headers
            .as_ref()?;
        Some(ResponseHeadersName {
            type_name: &headers.group.type_name,
            headers: headers.headers,
            alias_of: headers.alias_of.as_deref(),
        })
    }

    pub fn response_headers(&self, code: &str) -> Option<&str> {
        self.statuses
            .iter()
            .find(|status| status.code == code)
            .and_then(|status| status.headers.as_ref())
            .map(|headers| headers.group.name.as_str())
    }
}

pub struct ResponseHeadersName<'n, 'a> {
    pub type_name: &'n TypeName,
    pub headers: &'a [ParameterNode],
    pub alias_of: Option<&'n str>,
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
    direction: Direction,
    taken: &mut Allocator<'_>,
) -> Vec<ContentVariant<'a>> {
    if entries.len() < 2 {
        return Vec::new();
    }
    entries
        .into_iter()
        .map(|(content, shape)| {
            let media_type = content.media_type();
            let suffix = taken.naming.content_type_name(&media_type);
            let part = format!("`{}` {part_of} type", content.content_type);
            let type_name = taken.declare_or_reuse(
                part,
                format!("{base_name}{suffix}"),
                Some(shape),
                direction,
            );
            ContentVariant {
                media_type,
                content_type: &content.content_type,
                name: type_name.name.clone(),
                type_name,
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

pub fn request_body_shape(content: &MediaContent) -> BodyShape<'_> {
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

pub fn recursive_read_only_types(operation: &OperationNode, schemas: &SchemaMap) -> Vec<String> {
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
                && reaches_read_only(name, schemas)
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
    written_out(schema, schemas, &|name| {
        blobs.is_some_and(|blobs| {
            reached_from(name, schemas)
                .iter()
                .any(|reached| keeps_binary_as_string(reached, schemas, blobs))
        })
    })
}

pub fn request_body_without_read_only(schema: &SchemaNode, schemas: &SchemaMap) -> SchemaNode {
    written_out(schema, schemas, &|name| reaches_read_only(name, schemas))
}

fn reached_from(name: &str, schemas: &SchemaMap) -> IndexSet<String> {
    reachable(
        vec![&SchemaNode::Ref {
            name: name.to_string(),
        }],
        schemas,
    )
}

fn reaches_read_only(name: &str, schemas: &SchemaMap) -> bool {
    reached_from(name, schemas)
        .iter()
        .filter_map(|reached| schemas.get(reached))
        .any(has_read_only)
}

fn written_out(
    schema: &SchemaNode,
    schemas: &SchemaMap,
    differs: &dyn Fn(&str) -> bool,
) -> SchemaNode {
    fn rewrite<'s>(
        schema: &mut SchemaNode,
        schemas: &'s SchemaMap,
        differs: &dyn Fn(&str) -> bool,
        open: &mut Vec<&'s str>,
    ) {
        match schema {
            SchemaNode::Ref { name } => {
                let Some((name, resolved)) = schemas.get_key_value(name) else {
                    return;
                };
                if !open.contains(&name.as_str())
                    && ref_should_expand_for_strip_readonly(resolved)
                    && differs(name)
                {
                    *schema = resolved.clone();
                    open.push(name);
                    rewrite(schema, schemas, differs, open);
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
                    .for_each(|child| rewrite(child, schemas, differs, open));
            }
            SchemaNode::Array { items, .. } => rewrite(items, schemas, differs, open),
            SchemaNode::AllOf { items, .. }
            | SchemaNode::OneOf { items, .. }
            | SchemaNode::AnyOf { items, .. } => items
                .iter_mut()
                .for_each(|child| rewrite(child, schemas, differs, open)),
            _ => {}
        }
    }
    let mut typed = schema.clone();
    rewrite(&mut typed, schemas, differs, &mut Vec::new());
    typed
}

fn returned_schema<'a>(
    operation: &'a OperationNode,
    code: &str,
    declared: &'a SchemaNode,
) -> &'a SchemaNode {
    static TEXT: LazyLock<SchemaNode> = LazyLock::new(|| string_node(None));
    static BINARY: LazyLock<SchemaNode> = LazyLock::new(|| string_node(Some("binary")));
    match returned_shape(operation, code, declared) {
        Some(BodyShape::Text) => &TEXT,
        Some(BodyShape::Blob) => &BINARY,
        _ => declared,
    }
}

fn returned_shape<'a>(
    operation: &'a OperationNode,
    code: &str,
    declared: &'a SchemaNode,
) -> Option<BodyShape<'a>> {
    let content = operation.status_content(code)?;
    let schema = content.schema.as_ref().unwrap_or(declared);
    Some(response_body_shape(&content.media_type(), schema))
}

pub fn text_scalar_schema<'a>(
    operation: &'a OperationNode,
    code: &str,
    schemas: &'a IndexMap<String, SchemaNode>,
) -> Option<&'a SchemaNode> {
    let content = operation.status_content(code)?;
    let declared = content.schema.as_ref()?;
    if !matches!(
        response_body_shape(&content.media_type(), declared),
        BodyShape::Text
    ) {
        return None;
    }
    let mut resolved = declared;
    for _ in 0..schemas.len() {
        let SchemaNode::Ref { name } = resolved else {
            break;
        };
        resolved = schemas.get(specmint::cycles::resolve_ref_name(name, schemas))?;
    }
    let scalar = match resolved {
        SchemaNode::Primitive { primitive, .. } => matches!(
            primitive,
            PrimitiveKind::Integer | PrimitiveKind::Number | PrimitiveKind::Boolean
        ),
        SchemaNode::Enum { values, .. } => values
            .iter()
            .all(|value| matches!(value, EnumValue::Number(_) | EnumValue::Bool(_))),
        _ => false,
    };
    scalar.then_some(declared)
}

fn string_node(format: Option<&str>) -> SchemaNode {
    SchemaNode::Primitive {
        primitive: PrimitiveKind::String,
        format: format.map(str::to_string),
        constraints: Default::default(),
        nullable: false,
        description: None,
    }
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

pub fn response_body_shape<'a>(media_type: &MediaType, schema: &'a SchemaNode) -> BodyShape<'a> {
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
                for declared in styles.as_const_names(ctx.naming, &type_name) {
                    declare(declared, &slot);
                }
            } else {
                declare(type_name, &slot);
            }
        }
        let operations = OperationTypes::new(ctx.naming, ctx.spec);
        let exported = operations
            .iter()
            .filter(|_| styles.operations() == OperationsMode::Export);
        for operation in exported {
            let values: IndexMap<&str, Vec<EnumValue>> = operation.inline_enum_values();
            for (type_name, declares) in &operation.declared {
                if *declares == Declares::InlineEnum && styles.inlines_enums() {
                    continue;
                }
                let shape = values
                    .get(type_name.name.as_str())
                    .filter(|_| *declares == Declares::InlineEnum)
                    .map(|values| styles.inline_enum_shape(values));
                if shape == Some(EnumShape::AsConstObject) {
                    for declared in styles.as_const_names(ctx.naming, &type_name.name) {
                        declare(declared, &type_name.slot);
                    }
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
        let fallbacks = styles.enum_fallbacks(ctx.spec, ctx.naming);
        let ignored = styles.ignored_enum_options(&fallbacks);
        let mut warnings: Vec<String> = fallbacks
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
        let style = options.enum_options.style.as_str();
        warnings.extend(ignored.into_iter().map(|option| {
            format!(
                "plugins.ts.enum.{} has no effect with enum.type `{style}`, which writes no {}, so {path} ignores it",
                option.name(),
                option.writes()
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

    let exported = schema_types.styles.operations() == OperationsMode::Export;
    let emit = OperationEmit {
        export: "export ",
        inline_enums: schema_types.styles.inlines_enums(),
        keep: None,
    };
    let mut discarded = String::new();
    let target = if exported { &mut out } else { &mut discarded };
    for op_names in OperationTypes::new(schema_types.naming, spec).iter() {
        write_operation_types(target, op_names, schema_types, types_cfg, &emit)?;
        if schema_types.widened.take() {
            widened.push(format!("operation {}", op_names.operation().operation_id));
        }
    }

    Ok((out, widened))
}

struct OperationEmit<'k> {
    export: &'static str,
    inline_enums: bool,
    keep: Option<&'k IndexSet<String>>,
}

impl OperationEmit<'_> {
    fn keeps(&self, type_name: &TypeName) -> bool {
        type_name.reused_component().is_none()
            && self.keep.is_none_or(|keep| keep.contains(&type_name.name))
    }
}

fn write_operation_types(
    out: &mut String,
    op_names: &OperationTypeNames<'_>,
    schema_types: &SchemaTypeNames<'_>,
    types_cfg: &TsOptions,
    emit: &OperationEmit<'_>,
) -> Result<()> {
    let op = op_names.operation();
    let export = emit.export;

    for group in &op_names.param_groups {
        if emit.keeps(&group.type_name) {
            write_param_group(out, group, &op.parameters, schema_types, emit)?;
        }
    }

    for status in &op_names.statuses {
        if emit.keeps(&status.type_name) {
            write_response_type(out, status, schema_types, emit)?;
        }
        write_content_variants(out, &status.variants, schema_types, None, emit)?;
    }

    for headers in op_names.statuses.iter().filter_map(|s| s.headers.as_ref()) {
        if !emit.keeps(&headers.group.type_name) {
            continue;
        }
        match &headers.alias_of {
            Some(first) => {
                let _ = writeln!(out, "{export}type {} = {first};", headers.group.name);
                out.push('\n');
            }
            None => write_param_group(out, &headers.group, headers.headers, schema_types, emit)?,
        }
    }

    if let (Some(alias), Some(target)) = (
        op_names
            .success_alias_name()
            .filter(|alias| emit.keeps(alias))
            .map(|alias| &alias.name),
        op_names
            .success_status()
            .and_then(|code| op_names.status_type(code)),
    ) {
        let _ = writeln!(out, "{export}type {alias} = {target};");
        out.push('\n');
    }

    if let Some(body_name) = op_names.body_name().filter(|body| emit.keeps(body)) {
        let body_name = &body_name.name;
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
        let _ = writeln!(out, "{export}type {body_name} = {ts};");
        out.push('\n');
    }
    write_content_variants(
        out,
        &op_names.body_variants,
        schema_types,
        Some(types_cfg.strip_readonly),
        emit,
    )?;

    if emit.keeps(op_names.options_name()) {
        write_options_type(out, op_names, schema_types.styles.optional, export);
    }
    if emit.keeps(op_names.responses_name()) {
        write_responses_type(out, op_names, export);
    }
    Ok(())
}

pub struct LocalOperationTypes {
    pub source: String,
    pub declared: Vec<TypeName>,
    schema_imports: Vec<(String, Slot)>,
    namespace: Option<String>,
}

impl LocalOperationTypes {
    pub fn imports<'s>(
        &'s self,
        used: impl IntoIterator<Item = (&'s str, Slot)>,
    ) -> impl Iterator<Item = (String, Slot)> {
        let imports = match self.namespace {
            Some(_) => IndexSet::new(),
            None => self.used_from_types(used),
        };
        imports.into_iter()
    }

    pub fn namespace<'s>(
        &'s self,
        used: impl IntoIterator<Item = (&'s str, Slot)>,
    ) -> Option<&'s str> {
        let namespace = self.namespace.as_deref()?;
        (!self.used_from_types(used).is_empty()).then_some(namespace)
    }

    fn used_from_types<'s>(
        &'s self,
        used: impl IntoIterator<Item = (&'s str, Slot)>,
    ) -> IndexSet<(String, Slot)> {
        used.into_iter()
            .filter(|(name, _)| !self.declares(name))
            .map(|(name, slot)| (name.to_string(), slot))
            .chain(self.schema_imports.iter().cloned())
            .collect()
    }

    fn declares(&self, name: &str) -> bool {
        self.declared.iter().any(|type_name| type_name.name == name)
    }
}

pub struct SchemaExpression {
    pub text: String,
    pub imports: Vec<(String, Slot)>,
    pub uses_namespace: bool,
}

impl TsOptions {
    pub fn response_expression(
        &self,
        naming: &Naming,
        spec: &ParsedSpec,
        operation_types: &OperationTypes<'_>,
        schema: &SchemaNode,
    ) -> Result<SchemaExpression> {
        let styles = self.styles()?;
        let refs = Rc::new(RefCell::new(IndexSet::new()));
        let schema_types = SchemaTypeNames {
            used_refs: Some(refs.clone()),
            ..SchemaTypeNames::new(naming, &styles, &spec.schemas)
                .in_namespace(operation_types.namespace())
        };
        let text = schema_types.type_expression(&schema.without_write_only())?;
        let used: Vec<(String, Slot)> = refs
            .take()
            .into_iter()
            .map(|name| (schema_types.reference_type_name(&name), Slot::Schema(name)))
            .collect();
        let uses_namespace = operation_types.namespace().is_some() && !used.is_empty();
        Ok(SchemaExpression {
            text,
            imports: if uses_namespace { Vec::new() } else { used },
            uses_namespace,
        })
    }

    pub fn local_operation_types<'n>(
        &self,
        naming: &Naming,
        spec: &ParsedSpec,
        operation_types: &OperationTypes<'_>,
        used: impl IntoIterator<Item = &'n str>,
    ) -> Result<LocalOperationTypes> {
        let mut local = LocalOperationTypes {
            source: String::new(),
            declared: Vec::new(),
            schema_imports: Vec::new(),
            namespace: operation_types.namespace.clone(),
        };
        if self.operations == OperationsMode::Export {
            return Ok(local);
        }
        let mut wanted: IndexSet<String> = used.into_iter().map(str::to_string).collect();
        let styles = self.styles()?;
        let refs = Rc::new(RefCell::new(IndexSet::new()));
        let schema_types = SchemaTypeNames {
            used_refs: Some(refs.clone()),
            ..SchemaTypeNames::new(naming, &styles, &spec.schemas)
                .in_namespace(operation_types.namespace())
        };
        for op_names in operation_types.iter() {
            let keep = op_names.closure(&wanted);
            if keep.is_empty() {
                continue;
            }
            local.declared.extend(
                op_names
                    .declared
                    .iter()
                    .filter(|(type_name, declares)| {
                        *declares == Declares::Type && keep.contains(&type_name.name)
                    })
                    .map(|(type_name, _)| type_name.clone()),
            );
            let emit = OperationEmit {
                export: "",
                inline_enums: true,
                keep: Some(&keep),
            };
            write_operation_types(&mut local.source, op_names, &schema_types, self, &emit)?;
            schema_types.widened.take();
            refs.borrow_mut().extend(
                op_names
                    .reused()
                    .filter(|type_name| keep.contains(&type_name.name))
                    .filter_map(TypeName::reused_component)
                    .map(str::to_string),
            );
            wanted.retain(|name| !keep.contains(name));
        }
        local.schema_imports = refs
            .take()
            .into_iter()
            .map(|name| {
                let type_name = schema_types.reference_type_name(&name);
                (type_name, Slot::Schema(name))
            })
            .collect();
        Ok(local)
    }
}

fn variant_type(
    shape: BodyShape<'_>,
    schema_types: &SchemaTypeNames<'_>,
    request_strip_readonly: Option<bool>,
) -> Result<TsType> {
    let strip_readonly = request_strip_readonly.unwrap_or(false);
    match shape {
        BodyShape::Schema(schema) if request_strip_readonly.is_some() => {
            schema_to_type(schema, schema_types, strip_readonly)
        }
        BodyShape::Schema(schema) => {
            schema_to_type(&schema.without_write_only(), schema_types, false)
        }
        BodyShape::Form(schema) => {
            schema_to_type(schema, &schema_types.with_binary_as_blob(), strip_readonly)
        }
        BodyShape::Unknown => Ok(TsType::Keyword(
            schema_types.styles.mapping.empty_schema.as_str(),
        )),
        BodyShape::Text => Ok(TsType::Keyword("string")),
        BodyShape::Blob => Ok(TsType::Keyword("Blob")),
    }
}

fn write_content_variants(
    out: &mut String,
    variants: &[ContentVariant<'_>],
    schema_types: &SchemaTypeNames<'_>,
    request_strip_readonly: Option<bool>,
    emit: &OperationEmit<'_>,
) -> Result<()> {
    for variant in variants
        .iter()
        .filter(|variant| emit.keeps(&variant.type_name))
    {
        let ty = variant_type(variant.shape, schema_types, request_strip_readonly)?;
        let ts = schema_types.print(&ty);
        let _ = writeln!(out, "{}type {} = {ts};", emit.export, variant.name);
        out.push('\n');
    }
    Ok(())
}

fn write_options_type(
    out: &mut String,
    op_names: &OperationTypeNames<'_>,
    optional: OptionalType,
    export: &str,
) {
    let op = op_names.operation();
    let mut groups = Vec::new();
    for location in ParameterLocation::ALL {
        let key = location.options_key();
        match op_names.param_group(location) {
            Some(group) => groups.push(format!(
                "{};",
                optional.option_field(key, &group.name, !group.required)
            )),
            None if location == ParameterLocation::Cookie => {}
            None => groups.push(format!("{};", optional.option_field(key, "never", true))),
        }
    }
    let body_field = |body: &str| {
        format!(
            "{};",
            optional.option_field("body", body, !op.request_body_required)
        )
    };
    let name = op_names.options();
    if op_names.body_variants.is_empty() {
        let body = op_names.body().map_or_else(
            || format!("{};", optional.option_field("body", "never", true)),
            body_field,
        );
        let _ = writeln!(out, "{export}type {name} = {{");
        write_option_fields(out, "  ", std::iter::once(body).chain(groups));
        let _ = writeln!(out, "}};");
    } else {
        let _ = writeln!(out, "{export}type {name} =");
        let default = op
            .default_request_content()
            .map(|content| content.content_type.as_str());
        for variant in &op_names.body_variants {
            let content_type = quote(variant.content_type);
            let content_type_field = format!(
                "{};",
                optional.option_field(
                    "contentType",
                    &format!("{content_type} | {{ request: {content_type} }}"),
                    Some(variant.content_type) == default,
                )
            );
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

fn write_responses_type(out: &mut String, op_names: &OperationTypeNames<'_>, export: &str) {
    let name = op_names.responses();
    let _ = writeln!(out, "{export}type {name} = {{");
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
    emit: &OperationEmit<'_>,
) -> Result<()> {
    let mut fields = Vec::new();
    for p in parameters.iter().filter(|p| p.location == group.location) {
        if let (Some(values), Some(enum_name)) =
            (enum_values_of(&p.schema), group.enums.get(&p.name))
            && !emit.inline_enums
        {
            write_inline_enum(out, enum_name, values, schema_types, emit)?;
            out.push('\n');
        }
        let ty = parameter_type(group, p, schema_types, emit.inline_enums)?;
        let ts = schema_types.print(&ty);
        fields.push((p.name.as_str(), !p.required, ts));
    }

    let group_name = &group.name;
    let _ = writeln!(out, "{}type {group_name} = {{", emit.export);
    let optional = schema_types.styles.optional;
    for (name, is_optional, ts) in fields {
        let _ = writeln!(
            out,
            "  {};",
            optional.field(&property_key(name), &ts, is_optional)
        );
    }
    let _ = writeln!(out, "}};");
    out.push('\n');
    Ok(())
}

fn parameter_type(
    group: &ParamGroup,
    parameter: &ParameterNode,
    schema_types: &SchemaTypeNames<'_>,
    inline_enums: bool,
) -> Result<TsType> {
    match (
        enum_values_of(&parameter.schema),
        group.enums.get(&parameter.name),
    ) {
        (Some(values), Some(enum_name)) if !inline_enums => {
            let (printed, ty) = inline_enum_type(enum_name, values, schema_types);
            Ok(TsType::Declared {
                printed,
                ty: Box::new(ty),
            })
        }
        _ => schema_to_type(&parameter.schema, schema_types, false),
    }
}

fn inline_enum_type(
    type_name: &str,
    values: &[EnumValue],
    schema_types: &SchemaTypeNames<'_>,
) -> (String, TsType) {
    let styles = schema_types.styles;
    match styles.inline_enum_shape(values) {
        EnumShape::AsConstObject => (styles.enum_key_type_name(type_name), literal_union(values)),
        EnumShape::TsEnum => {
            let members = styles.enum_members(schema_types.naming, type_name, type_name, values);
            (
                type_name.to_string(),
                enum_union(type_name, None, values, &members),
            )
        }
        EnumShape::LiteralType => (type_name.to_string(), literal_union(values)),
    }
}

fn status_type(
    status: &StatusType<'_>,
    schema_types: &SchemaTypeNames<'_>,
    error_code: Option<(&str, &TsType)>,
) -> Result<TsType> {
    let written = |schema: &SchemaNode, schema_types: &SchemaTypeNames<'_>| {
        let schema = match error_code {
            Some((reference, _)) => rewrite_error_code_refs(schema, reference).without_write_only(),
            None => schema.without_write_only(),
        };
        let schema_types = SchemaTypeNames {
            local_enum: error_code,
            ..schema_types.clone()
        };
        schema_to_type(&schema, &schema_types, false)
    };
    if status.variants.is_empty() {
        return if status.blob {
            written(status.schema, &schema_types.with_binary_as_blob())
        } else {
            written(status.schema, schema_types)
        };
    }
    let mut seen = IndexSet::new();
    let mut members = Vec::new();
    for variant in &status.variants {
        let member = match variant.shape {
            BodyShape::Schema(schema) | BodyShape::Form(schema) => written(schema, schema_types)?,
            BodyShape::Unknown => TsType::Keyword("unknown"),
            BodyShape::Text => TsType::Keyword("string"),
            BodyShape::Blob => TsType::Keyword("Blob"),
        };
        if seen.insert(schema_types.print(&member)) {
            members.push(member);
        }
    }
    Ok(TsType::Union(members))
}

fn write_response_type(
    out: &mut String,
    status: &StatusType<'_>,
    schema_types: &SchemaTypeNames<'_>,
    emit: &OperationEmit<'_>,
) -> Result<()> {
    let type_name = &status.name;
    let export = emit.export;
    let error_code = match (
        collect_error_code_values(status.schema),
        &status.error_code,
        emit.inline_enums,
    ) {
        (Some(values), Some(error_code_name), false) => {
            let reference = write_inline_enum(out, error_code_name, &values, schema_types, emit)?;
            out.push('\n');
            let (_, ty) = inline_enum_type(error_code_name, &values, schema_types);
            Some((reference, ty))
        }
        _ => None,
    };
    let ty = status_type(
        status,
        schema_types,
        error_code
            .as_ref()
            .map(|(reference, ty)| (reference.as_str(), ty)),
    )?;
    let ts = schema_types.print(&ty);
    let _ = writeln!(out, "{export}type {type_name} = {ts};");
    out.push('\n');
    Ok(())
}

fn write_inline_enum(
    out: &mut String,
    type_name: &str,
    values: &[EnumValue],
    schema_types: &SchemaTypeNames<'_>,
    emit: &OperationEmit<'_>,
) -> Result<String> {
    let styles = schema_types.styles;
    let naming = schema_types.naming;
    match styles.inline_enum_shape(values) {
        EnumShape::AsConstObject => {
            let key_type_name = styles.enum_key_type_name(type_name);
            write_as_const_object(out, type_name, &key_type_name, values, styles, naming);
            Ok(key_type_name)
        }
        EnumShape::TsEnum => {
            let members = styles.enum_members(naming, type_name, type_name, values);
            write_ts_enum(out, type_name, &members, values, styles.const_enum(None));
            Ok(type_name.to_string())
        }
        EnumShape::LiteralType => {
            let union = schema_to_ts(
                &SchemaNode::Enum {
                    values: values.to_vec(),
                    nullable: false,
                    is_const: false,
                    description: None,
                },
                schema_types,
                false,
            )?;
            let _ = writeln!(out, "{}type {type_name} = {union};", emit.export);
            Ok(type_name.to_string())
        }
    }
}

fn write_as_const_object(
    out: &mut String,
    type_name: &str,
    key_type_name: &str,
    values: &[EnumValue],
    styles: &TypeStyles,
    naming: &Naming,
) {
    let object_name = styles.enum_object_name(naming, type_name);
    let _ = writeln!(out, "export const {object_name} = {{");
    for (key, value) in styles.as_const_keys(values).iter().zip(values) {
        let _ = writeln!(out, "  {key}: {},", value.literal());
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
    type_name: &str,
    members: &[String],
    values: &[EnumValue],
    is_const: bool,
) {
    let keyword = if is_const { "const enum" } else { "enum" };
    let _ = writeln!(out, "export {keyword} {type_name} {{");
    for (member, value) in members.iter().zip(values) {
        let _ = writeln!(out, "  {member} = {},", value.literal());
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
            untyped,
            typeless,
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
                untyped: *untyped,
                typeless: *typeless,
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
            let styles = schema_types.styles;
            let members = styles.enum_members(schema_types.naming, schema_name, type_name, values);
            let is_const = styles.const_enum(Some(schema_name));
            write_ts_enum(out, type_name, &members, values, is_const);
        }
        (SchemaNode::Enum { values, .. }, Some(EnumShape::AsConstObject)) => {
            let key_type_name = schema_types.reference_type_name(schema_name);
            let styles = schema_types.styles;
            write_as_const_object(
                out,
                type_name,
                &key_type_name,
                values,
                styles,
                schema_types.naming,
            );
        }
        (
            SchemaNode::Object {
                nullable: false, ..
            },
            _,
        ) if schema_types.styles.syntax(schema_name) == ObjectSyntax::Interface => {
            if let Some(ty) = schema_types.declaration_of(schema_name)? {
                let body = schema_types.print(&ty);
                let _ = writeln!(out, "export interface {type_name} {body}");
            }
        }
        _ => {
            if let Some(ty) = schema_types.declaration_of(schema_name)? {
                let ts = schema_types.print(&ty);
                let _ = writeln!(out, "export type {type_name} = {ts};");
            }
        }
    }
    Ok(())
}

fn object_interface_type(
    schema: &SchemaNode,
    schema_types: &SchemaTypeNames<'_>,
    strip_readonly: bool,
) -> Result<ObjectType> {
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

    let mut object = object_type(
        properties,
        required,
        readonly_properties,
        additional_properties.as_deref(),
        schema_types,
        strip_readonly,
    )?;
    object.interface = true;
    Ok(object)
}

fn object_type(
    properties: &IndexMap<String, SchemaNode>,
    required: &[String],
    readonly_properties: &[String],
    additional_properties: Option<&SchemaNode>,
    schema_types: &SchemaTypeNames<'_>,
    strip_readonly: bool,
) -> Result<ObjectType> {
    let mut fields = Vec::new();
    for (prop, prop_schema) in properties {
        if strip_readonly && readonly_properties.iter().any(|r| r == prop) {
            continue;
        }
        fields.push(ObjectField {
            name: prop.clone(),
            key: property_key(prop),
            optional: !required.iter().any(|r| r == prop),
            ty: schema_to_type(prop_schema, schema_types, strip_readonly)?,
            description: prop_schema_description(prop_schema).map(str::to_string),
        });
    }
    let index = match additional_properties {
        Some(SchemaNode::Unknown { .. }) => Some(TsType::Keyword(
            schema_types.styles.mapping.unknown.as_str(),
        )),
        Some(additional) => {
            let additional = schema_to_type(additional, schema_types, strip_readonly)?;
            Some(index_type(additional, &fields, schema_types))
        }
        None => None,
    };
    Ok(ObjectType {
        fields,
        index,
        interface: false,
    })
}

fn index_type(
    additional: TsType,
    fields: &[ObjectField],
    schema_types: &SchemaTypeNames<'_>,
) -> TsType {
    let printed = schema_types.print(&additional);
    if printed == "any" || printed == "unknown" {
        return additional;
    }
    let nullable_additional = printed.strip_suffix(" | null").map(str::to_string);
    let mut seen = vec![printed];
    let mut parts = vec![additional];
    for field in fields {
        let ts = schema_types.print(&field.ty);
        if !seen.contains(&ts) && nullable_additional.as_ref() != Some(&ts) {
            seen.push(ts);
            parts.push(field.ty.clone());
            schema_types.widened.set(true);
        }
    }
    if fields.iter().any(|field| field.optional) {
        parts.push(TsType::Keyword("undefined"));
    }
    TsType::Union(parts)
}

fn member_expression(type_name: &str, member: &str) -> String {
    if member.starts_with('\'') {
        format!("{type_name}[{member}]")
    } else {
        format!("{type_name}.{member}")
    }
}

fn enum_union(
    type_name: &str,
    schema: Option<&str>,
    values: &[EnumValue],
    members: &[String],
) -> TsType {
    TsType::Union(
        values
            .iter()
            .zip(members)
            .map(|(value, member)| {
                TsType::Member(Box::new(EnumMember {
                    type_name: type_name.to_string(),
                    schema: schema.map(str::to_string),
                    expression: member_expression(type_name, member),
                    value: value.clone(),
                }))
            })
            .collect(),
    )
}

fn literal_union(values: &[EnumValue]) -> TsType {
    TsType::Union(
        values
            .iter()
            .filter(|value| !matches!(value, EnumValue::Null))
            .cloned()
            .map(TsType::Literal)
            .collect(),
    )
}

fn schema_to_ts(
    schema: &SchemaNode,
    schema_types: &SchemaTypeNames<'_>,
    strip_readonly: bool,
) -> Result<String> {
    Ok(schema_types.print(&schema_to_type(schema, schema_types, strip_readonly)?))
}

fn schema_to_type(
    schema: &SchemaNode,
    schema_types: &SchemaTypeNames<'_>,
    strip_readonly: bool,
) -> Result<TsType> {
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
                let expanded = schema_to_type(resolved, &inner, true);
                schema_types.widened.set(widened);
                return expanded;
            }
            let printed = schema_types.render_ref(name);
            let reference = match schema_types.local_enum {
                Some((local, ty)) if local == name => TsType::Declared {
                    printed,
                    ty: Box::new(ty.clone()),
                },
                _ => TsType::Reference {
                    printed,
                    target: name.clone(),
                },
            };
            Ok(reference.nullable(schema_types.reference_adds_null(name)))
        }
        SchemaNode::Primitive {
            primitive: PrimitiveKind::String,
            format: Some(format),
            nullable,
            ..
        } if schema_types.binary_as_blob && format == "binary" => {
            Ok(TsType::Keyword("Blob").nullable(*nullable))
        }
        SchemaNode::Primitive {
            primitive,
            format,
            nullable,
            ..
        } => {
            let mapping = schema_types.styles.mapping;
            let base = match primitive {
                _ if mapping.mapped(*primitive, format.as_deref()) == Some(Mapped::Date) => "Date",
                _ if mapping.mapped(*primitive, format.as_deref()) == Some(Mapped::Bigint) => {
                    "bigint"
                }
                PrimitiveKind::String => "string",
                PrimitiveKind::Number | PrimitiveKind::Integer => "number",
                PrimitiveKind::Boolean => "boolean",
                PrimitiveKind::Null => "null",
            };
            Ok(TsType::Keyword(base).nullable(*nullable))
        }
        SchemaNode::Array {
            items, nullable, ..
        } => {
            let inner = schema_to_type(items, schema_types, strip_readonly)?;
            let shape = item_shape(items, schema_types, strip_readonly);
            let form = match (schema_types.styles.array, shape) {
                (ArrayType::Generic, _) => ArrayForm::Generic,
                (ArrayType::Array, ArrayItemShape::UnionOrIntersection) => ArrayForm::Grouped,
                (ArrayType::Array, ArrayItemShape::Plain) => ArrayForm::Suffix,
            };
            Ok(TsType::Array {
                items: Box::new(inner),
                form,
            }
            .nullable(*nullable))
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
                let unknown = TsType::Keyword(schema_types.styles.mapping.unknown.as_str());
                if let Some(additional) = additional_properties {
                    match additional.as_ref() {
                        SchemaNode::Unknown { .. } => {
                            return Ok(unknown.nullable(*nullable));
                        }
                        other => {
                            let value = schema_to_type(other, schema_types, strip_readonly)?;
                            return Ok(TsType::Record(Box::new(value)).nullable(*nullable));
                        }
                    }
                }
                return Ok(unknown.nullable(*nullable));
            }
            let body = object_type(
                properties,
                required,
                readonly_properties,
                additional_properties.as_deref(),
                schema_types,
                strip_readonly,
            )?;
            Ok(TsType::Object(Box::new(body)).nullable(*nullable))
        }
        SchemaNode::Enum {
            values, nullable, ..
        } => {
            let union = if values.is_empty() {
                TsType::Keyword("never")
            } else {
                TsType::Union(
                    values
                        .iter()
                        .map(|value| match value {
                            EnumValue::Null => TsType::Keyword("null"),
                            EnumValue::String(_) | EnumValue::Number(_) | EnumValue::Bool(_) => {
                                TsType::Literal(value.clone())
                            }
                        })
                        .collect(),
                )
            };
            Ok(union.nullable(*nullable))
        }
        SchemaNode::AllOf { items, nullable } => {
            if items.len() == 1 {
                let ty = schema_to_type(&items[0], schema_types, strip_readonly)?;
                return Ok(ty.nullable(*nullable));
            }
            let merged = merge_adjacent_allof_objects(items);
            let parts = merged
                .iter()
                .map(|i| {
                    let ty = schema_to_type(i, schema_types, strip_readonly)?;
                    let grouped = item_shape(i, schema_types, strip_readonly)
                        == ArrayItemShape::UnionOrIntersection;
                    Ok((ty, grouped))
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(TsType::Intersection(parts).nullable(*nullable))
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
                return Ok(TsType::Keyword(if saw_null { "null" } else { "never" }));
            }
            saw_null |= non_null.iter().any(|item| {
                MemberTag::of(discriminator.as_ref(), item, schema_types.schemas) != MemberTag::Free
                    && object_allows_null(item, schema_types.schemas)
            });
            let parts = discriminated_union_parts(
                &non_null,
                discriminator.as_ref(),
                schema_types,
                strip_readonly,
            )?;
            Ok(TsType::Union(parts).nullable(saw_null))
        }
        SchemaNode::Unknown { .. } => Ok(TsType::Keyword(
            schema_types.styles.mapping.empty_schema.as_str(),
        )),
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
) -> Result<Vec<TsType>> {
    items
        .iter()
        .map(|item| {
            let base = schema_to_type(item, schema_types, strip_readonly)?;
            let Some(disc) = discriminator else {
                return Ok(base);
            };
            let values = match MemberTag::of(discriminator, item, schema_types.schemas) {
                MemberTag::Free => return Ok(base),
                MemberTag::Narrow(values) | MemberTag::Conflict(values) => values,
            };
            let printed = schema_types.tag_type(item, &disc.property_name, &values);
            Ok(TsType::Tagged(Box::new(TaggedType {
                base,
                property: disc.property_name.clone(),
                key: property_key(&disc.property_name),
                tag: TsType::Declared {
                    printed,
                    ty: Box::new(literal_union(&values)),
                },
            })))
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
                    untyped: left_untyped,
                    typeless: left_typeless,
                }),
                SchemaNode::Object {
                    properties: right_props,
                    required: right_req,
                    readonly_properties: right_ro,
                    writeonly_properties: right_wo,
                    additional_properties: right_ap,
                    nullable: right_null,
                    description: right_desc,
                    untyped: right_untyped,
                    typeless: right_typeless,
                },
            ) => {
                *left_untyped &= right_untyped;
                *left_typeless &= right_typeless;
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
