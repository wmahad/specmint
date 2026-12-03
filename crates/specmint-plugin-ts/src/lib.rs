use std::fmt::Write as _;
use std::path::PathBuf;

use indexmap::IndexMap;

use schemars::JsonSchema;
use serde::Deserialize;
use specmint::adapter::{
    Discriminator, EnumValue, OperationNode, ParameterLocation, ParameterNode, ParsedSpec,
    PrimitiveKind, SchemaNode,
};

use specmint::config::{CaseStyle, Config, OverrideKind, OverrideMatch, PluginOutput};
use specmint::error::Result;
use specmint::naming::{Naming, Override, OverrideSet, to_case};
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

    pub fn writes_as_const_object(&self, schema_name: &str, schema: &SchemaNode) -> bool {
        matches!(
            schema,
            SchemaNode::Enum {
                is_const: false,
                ..
            }
        ) && self.enum_style(schema_name) == EnumStyle::AsConst
    }
}

const AS_CONST_TYPE_SUFFIX: &str = "Key";

pub struct TypeNames<'a> {
    pub naming: &'a Naming,
    styles: &'a TypeStyles,
    schemas: &'a IndexMap<String, SchemaNode>,
}

impl<'a> TypeNames<'a> {
    pub fn new(
        naming: &'a Naming,
        styles: &'a TypeStyles,
        schemas: &'a IndexMap<String, SchemaNode>,
    ) -> Self {
        Self {
            naming,
            styles,
            schemas,
        }
    }

    pub fn of(&self, schema_name: &str) -> String {
        let declared = self.naming.schema_type_name(schema_name);
        match self.schemas.get(schema_name) {
            Some(schema) if self.styles.writes_as_const_object(schema_name, schema) => {
                format!("{declared}{AS_CONST_TYPE_SUFFIX}")
            }
            _ => declared,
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

    pub fn import_path(&self) -> String {
        specmint::write::relative_import(&self.output.path)
    }
}

pub struct OperationTypeNames<'a> {
    base: String,
    operation: &'a OperationNode,
}

impl<'a> OperationTypeNames<'a> {
    pub fn new(naming: &Naming, operation: &'a OperationNode) -> Self {
        Self {
            base: naming.operation_type_base(&operation.operation_id),
            operation,
        }
    }

    fn is_query(&self) -> bool {
        self.operation.method.eq_ignore_ascii_case("get")
    }

    pub fn response(&self, status: &str) -> String {
        format!("{}{status}", self.base)
    }

    pub fn success_status(&self) -> Option<&'a str> {
        self.operation
            .responses
            .keys()
            .find(|code| code.starts_with('2'))
            .map(String::as_str)
    }

    pub fn success_response(&self) -> Option<String> {
        self.success_status()?;
        let kind = if self.is_query() {
            "QueryResponse"
        } else {
            "MutationResponse"
        };
        Some(format!("{}{kind}", self.base))
    }

    pub fn request(&self) -> Option<String> {
        self.operation.request_body.as_ref()?;
        let kind = if self.is_query() {
            "QueryRequest"
        } else {
            "MutationRequest"
        };
        Some(format!("{}{kind}", self.base))
    }

    pub fn params(&self, location: ParameterLocation) -> Option<String> {
        let group = match location {
            ParameterLocation::Query => "QueryParams",
            ParameterLocation::Path => "PathParams",
            ParameterLocation::Header => "HeaderParams",
            ParameterLocation::Cookie => return None,
        };
        Some(format!("{}{group}", self.base))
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

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = TsOptions::from_config(ctx.config)?;
        let styles = options.styles()?;
        let names = TypeNames::new(ctx.naming, &styles, &ctx.spec.schemas);
        let body = render_types(ctx.spec, &names, &options)?;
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

fn render_types(spec: &ParsedSpec, names: &TypeNames<'_>, types_cfg: &TsOptions) -> Result<String> {
    let mut out = String::new();

    for (name, schema) in &spec.schemas {
        let type_name = names.naming.schema_type_name(name);
        let enum_style = names.styles.enum_style(name);
        let syntax = names.styles.syntax(name);
        write_declaration(
            &mut out,
            name,
            &type_name,
            schema,
            &TypeRenderCtx {
                names,
                enum_style,
                syntax,
                strip_readonly: false,
                schemas: &spec.schemas,
            },
        )?;
        out.push('\n');
    }

    for op in &spec.operations {
        let op_names = OperationTypeNames::new(names.naming, op);

        for location in [
            ParameterLocation::Query,
            ParameterLocation::Path,
            ParameterLocation::Header,
        ] {
            let group_name = op_names
                .params(location)
                .expect("written locations have a name");
            write_param_group(
                &mut out,
                &group_name,
                &op.parameters,
                location,
                names,
                &spec.schemas,
            )?;
        }

        for (code, schema) in &op.responses {
            write_response_type(
                &mut out,
                &op_names.response(code),
                schema,
                names,
                &spec.schemas,
            )?;
        }

        if let (Some(alias), Some(code)) = (op_names.success_response(), op_names.success_status())
        {
            let _ = writeln!(out, "export type {alias} = {};", op_names.response(code));
            out.push('\n');
        }

        if let (Some(request), Some(body)) = (op_names.request(), &op.request_body) {
            let ts = schema_to_ts(body, names, types_cfg.strip_readonly, &spec.schemas)?;
            let _ = writeln!(out, "export type {request} = {ts};");
            out.push('\n');
        }
    }

    Ok(out)
}

fn write_param_group(
    out: &mut String,
    group_name: &str,
    parameters: &[ParameterNode],
    location: ParameterLocation,
    names: &TypeNames<'_>,
    schemas: &indexmap::IndexMap<String, SchemaNode>,
) -> Result<()> {
    let params: Vec<_> = parameters
        .iter()
        .filter(|p| p.location == location)
        .collect();
    if params.is_empty() {
        return Ok(());
    }

    let mut fields = Vec::new();
    for p in &params {
        let ts = if let Some(values) = enum_values_of(&p.schema) {
            let enum_name = format!("{group_name}{}", to_case(&p.name, CaseStyle::PascalCase));
            write_string_enum(out, &enum_name, values, names)?;
            out.push('\n');
            enum_name
        } else {
            schema_to_ts(&p.schema, names, false, schemas)?
        };
        fields.push((p.name.as_str(), !p.required, ts));
    }

    let _ = writeln!(out, "export type {group_name} = {{");
    for (name, optional, ts) in fields {
        let key = ts_property_key(name);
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
    type_name: &str,
    schema: &SchemaNode,
    names: &TypeNames<'_>,
    schemas: &indexmap::IndexMap<String, SchemaNode>,
) -> Result<()> {
    let error_code_name = format!("{type_name}ErrorCode");

    if let Some(values) = collect_error_code_values(schema)
        && !values.is_empty()
    {
        write_string_enum(out, &error_code_name, &values, names)?;
        out.push('\n');
        let rewritten = rewrite_error_code_refs(schema, &error_code_name);
        let rewritten = rewritten.without_write_only();
        let ts = schema_to_ts(&rewritten, names, false, schemas)?;
        let _ = writeln!(out, "export type {type_name} = {ts};");
        out.push('\n');
        return Ok(());
    }

    let schema = schema.without_write_only();
    let ts = schema_to_ts(&schema, names, false, schemas)?;
    let _ = writeln!(out, "export type {type_name} = {ts};");
    out.push('\n');
    Ok(())
}

fn write_string_enum(
    out: &mut String,
    type_name: &str,
    values: &[EnumValue],
    names: &TypeNames<'_>,
) -> Result<()> {
    let _ = writeln!(out, "export enum {type_name} {{");
    for value in values {
        match value {
            EnumValue::String(s) => {
                let member = names.naming.enum_member_name(type_name, s);
                let _ = writeln!(out, "  {member} = '{s}',");
            }
            EnumValue::Number(n) => {
                let member = format!("Value{n}").replace('.', "_");
                let _ = writeln!(out, "  {member} = {n},");
            }
            EnumValue::Bool(b) => {
                let member = if *b { "True" } else { "False" };
                let _ = writeln!(out, "  {member} = {b},");
            }
            EnumValue::Null => {
                let _ = writeln!(out, "  Null = null,");
            }
        }
    }
    let _ = writeln!(out, "}}");
    Ok(())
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
        SchemaNode::AnyOf { items, nullable } => SchemaNode::AnyOf {
            items: items
                .iter()
                .map(|i| rewrite_error_code_refs(i, error_code_name))
                .collect(),
            nullable: *nullable,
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

struct TypeRenderCtx<'a> {
    names: &'a TypeNames<'a>,
    enum_style: EnumStyle,
    syntax: ObjectSyntax,
    strip_readonly: bool,
    schemas: &'a indexmap::IndexMap<String, SchemaNode>,
}

fn write_declaration(
    out: &mut String,
    schema_name: &str,
    type_name: &str,
    schema: &SchemaNode,
    ctx: &TypeRenderCtx<'_>,
) -> Result<()> {
    let names = ctx.names;
    let enum_style = ctx.enum_style;
    let syntax = ctx.syntax;
    let strip_readonly = ctx.strip_readonly;
    let schemas = ctx.schemas;
    match (schema, enum_style) {
        (SchemaNode::Enum { values, .. }, EnumStyle::Enum) => {
            let _ = writeln!(out, "export enum {type_name} {{");
            for value in values {
                match value {
                    EnumValue::String(s) => {
                        let member =
                            names
                                .naming
                                .enum_member_name_for_schema(schema_name, type_name, s);
                        let _ = writeln!(out, "  {member} = '{s}',");
                    }
                    EnumValue::Number(n) => {
                        let member = format!("Value{n}").replace('.', "_");
                        let _ = writeln!(out, "  {member} = {n},");
                    }
                    EnumValue::Bool(b) => {
                        let member = if *b { "True" } else { "False" };
                        let _ = writeln!(out, "  {member} = {b},");
                    }
                    EnumValue::Null => {
                        let _ = writeln!(out, "  Null = null,");
                    }
                }
            }
            let _ = writeln!(out, "}}");
        }
        (SchemaNode::Enum { values, .. }, EnumStyle::AsConst)
            if names.styles.writes_as_const_object(schema_name, schema) =>
        {
            let object_name = as_const_object_name(type_name);
            let _ = writeln!(out, "export const {object_name} = {{");
            for value in values {
                let (key, literal) = match value {
                    EnumValue::String(s) => (s.clone(), ts_string_literal(s)),
                    EnumValue::Number(n) => (n.to_string(), n.to_string()),
                    EnumValue::Bool(b) => (b.to_string(), b.to_string()),
                    EnumValue::Null => continue,
                };
                let _ = writeln!(out, "  {}: {literal},", ts_property_key(&key));
            }
            let _ = writeln!(out, "}} as const;");
            out.push('\n');
            let _ = writeln!(
                out,
                "export type {} = (typeof {object_name})[keyof typeof {object_name}];",
                names.of(schema_name)
            );
        }
        (
            SchemaNode::Object {
                nullable: false, ..
            },
            _,
        ) if syntax == ObjectSyntax::Interface => {
            let body = object_interface_body(schema, names, strip_readonly, schemas)?;
            let _ = writeln!(out, "export interface {type_name} {body}");
        }
        _ => {
            let ts = schema_to_ts(schema, names, strip_readonly, schemas)?;
            let _ = writeln!(out, "export type {type_name} = {ts};");
        }
    }
    Ok(())
}

fn object_interface_body(
    schema: &SchemaNode,
    names: &TypeNames<'_>,
    strip_readonly: bool,
    schemas: &indexmap::IndexMap<String, SchemaNode>,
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

    let mut body = String::from("{\n");
    for (prop, prop_schema) in properties {
        if strip_readonly && readonly_properties.iter().any(|r| r == prop) {
            continue;
        }
        let optional = !required.iter().any(|r| r == prop);
        let ts = schema_to_ts(prop_schema, names, strip_readonly, schemas)?;
        let key = ts_property_key(prop);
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
    }
    if let Some(additional) = additional_properties {
        let ts = schema_to_ts(additional, names, strip_readonly, schemas)?;
        let _ = writeln!(body, "  [key: string]: {ts};");
    }
    body.push('}');
    Ok(body)
}

fn schema_to_ts(
    schema: &SchemaNode,
    names: &TypeNames<'_>,
    strip_readonly: bool,
    schemas: &indexmap::IndexMap<String, SchemaNode>,
) -> Result<String> {
    match schema {
        SchemaNode::Ref { name } => {
            if strip_readonly
                && let Some(resolved) = schemas.get(name)
                && ref_should_expand_for_strip_readonly(resolved)
            {
                return schema_to_ts(resolved, names, true, schemas);
            }
            Ok(names.of(name))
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
            let item = items_without_root_nullable(items);
            let inner = schema_to_ts(&item, names, strip_readonly, schemas)?;
            let shape = array_item_shape(&item, strip_readonly, schemas);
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
                            let ts = schema_to_ts(other, names, strip_readonly, schemas)?;
                            return Ok(nullable_type(&format!("Record<string, {ts}>"), *nullable));
                        }
                    }
                }
                return Ok(nullable_type("any", *nullable));
            }
            let mut body = String::from("{\n");
            for (prop, prop_schema) in properties {
                if strip_readonly && readonly_properties.iter().any(|r| r == prop) {
                    continue;
                }
                let optional = !required.iter().any(|r| r == prop);
                let ts = schema_to_ts(prop_schema, names, strip_readonly, schemas)?;
                let key = ts_property_key(prop);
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
            }
            if let Some(additional) = additional_properties {
                let ts = schema_to_ts(additional, names, strip_readonly, schemas)?;
                let _ = writeln!(body, "  [key: string]: {ts};");
            }
            body.push('}');
            Ok(nullable_type(&body, *nullable))
        }
        SchemaNode::Enum {
            values, nullable, ..
        } => {
            let parts: Vec<String> = values
                .iter()
                .map(|v| match v {
                    EnumValue::String(s) => format!("'{s}'"),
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
                let ts = schema_to_ts(&items[0], names, strip_readonly, schemas)?;
                return Ok(nullable_type(&ts, *nullable));
            }
            let merged = merge_adjacent_allof_objects(items);
            let parts = merged
                .iter()
                .map(|i| schema_to_ts(i, names, strip_readonly, schemas))
                .collect::<Result<Vec<_>>>()?;
            Ok(nullable_type(&parts.join(" & "), *nullable))
        }
        SchemaNode::OneOf {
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
                names,
                strip_readonly,
                schemas,
            )?;
            Ok(nullable_type(&parts.join(" | "), saw_null))
        }
        SchemaNode::AnyOf { items, nullable } => {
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
            let parts = non_null
                .iter()
                .map(|i| schema_to_ts(i, names, strip_readonly, schemas))
                .collect::<Result<Vec<_>>>()?;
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
        SchemaNode::Enum { values, .. } if values.len() > 1 => ArrayItemShape::UnionOrIntersection,
        SchemaNode::Enum { values, .. } if values.iter().any(|v| matches!(v, EnumValue::Null)) => {
            ArrayItemShape::UnionOrIntersection
        }
        _ => ArrayItemShape::Plain,
    }
}

fn discriminated_union_parts(
    items: &[&SchemaNode],
    discriminator: Option<&Discriminator>,
    names: &TypeNames<'_>,
    strip_readonly: bool,
    schemas: &IndexMap<String, SchemaNode>,
) -> Result<Vec<String>> {
    let Some(disc) = discriminator else {
        return items
            .iter()
            .map(|i| schema_to_ts(i, names, strip_readonly, schemas))
            .collect();
    };

    let mut parts = Vec::with_capacity(items.len());
    let mut used_values = std::collections::HashSet::new();

    for (value, schema_name) in &disc.mapping {
        let Some(item) = items.iter().find(|i| match i {
            SchemaNode::Ref { name } => name == schema_name,
            _ => false,
        }) else {
            continue;
        };
        used_values.insert(value.as_str());
        let base = schema_to_ts(item, names, strip_readonly, schemas)?;
        let lit = ts_string_literal(value);
        parts.push(format!("({base} & {{ {}: {} }})", disc.property_name, lit));
    }

    for item in items {
        let SchemaNode::Ref { name } = item else {
            parts.push(schema_to_ts(item, names, strip_readonly, schemas)?);
            continue;
        };
        if disc.mapping.values().any(|n| n == name) {
            continue;
        }
        let base = schema_to_ts(item, names, strip_readonly, schemas)?;
        let lit = ts_string_literal(name);
        parts.push(format!("({base} & {{ {}: {} }})", disc.property_name, lit));
    }

    let _ = used_values;
    Ok(parts)
}

fn as_const_object_name(type_name: &str) -> String {
    let name = kubb_camel_case(type_name);
    let starts_with_digit = name.chars().next().is_none_or(|c| c.is_ascii_digit());
    if starts_with_digit || RESERVED_VAR_NAMES.contains(&name.as_str()) {
        format!("_{name}")
    } else {
        name
    }
}

fn kubb_camel_case(text: &str) -> String {
    let chars: Vec<char> = text.trim().chars().collect();
    let mut spaced = String::with_capacity(chars.len() * 2);
    for (i, &c) in chars.iter().enumerate() {
        let prev = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1).copied();
        let lower_or_digit_then_upper = prev
            .is_some_and(|p| p.is_ascii_lowercase() || p.is_ascii_digit())
            && c.is_ascii_uppercase();
        let acronym_then_word = prev.is_some_and(|p| p.is_ascii_uppercase())
            && c.is_ascii_uppercase()
            && next.is_some_and(|n| n.is_ascii_lowercase());
        if lower_or_digit_then_upper || acronym_then_word {
            spaced.push(' ');
        }
        spaced.push(c);
    }
    spaced
        .split(|c: char| c.is_whitespace() || "-_./\\:".contains(c))
        .filter(|word| !word.is_empty())
        .enumerate()
        .map(|(i, word)| {
            if word.chars().count() > 1 && word == word.to_uppercase() {
                return word.to_string();
            }
            let mut rest = word.chars();
            let head = rest.next().map_or_else(String::new, |h| {
                if i == 0 {
                    h.to_lowercase().collect()
                } else {
                    h.to_uppercase().collect()
                }
            });
            head + rest.as_str()
        })
        .collect::<String>()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

const RESERVED_VAR_NAMES: &[&str] = &[
    "abstract",
    "arguments",
    "await",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "double",
    "else",
    "enum",
    "eval",
    "export",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "function",
    "goto",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "int",
    "interface",
    "let",
    "long",
    "native",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "volatile",
    "while",
    "with",
    "yield",
    "Array",
    "Date",
    "hasOwnProperty",
    "Infinity",
    "isFinite",
    "isNaN",
    "isPrototypeOf",
    "length",
    "Math",
    "name",
    "NaN",
    "Number",
    "Object",
    "prototype",
    "String",
    "toString",
    "undefined",
    "valueOf",
];

fn ts_string_literal(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn ts_property_key(name: &str) -> String {
    if is_ts_identifier(name) {
        name.to_string()
    } else {
        ts_string_literal(name)
    }
}

fn is_ts_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c == '_' || c == '$' || c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c == '_' || c == '$' || c.is_ascii_alphanumeric())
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
                *left_null = *left_null || *right_null;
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

fn items_without_root_nullable(items: &SchemaNode) -> SchemaNode {
    let mut item = items.clone();
    match &mut item {
        SchemaNode::Ref { .. } | SchemaNode::Unknown { .. } => {}
        SchemaNode::Object { nullable, .. }
        | SchemaNode::Array { nullable, .. }
        | SchemaNode::Enum { nullable, .. }
        | SchemaNode::Primitive { nullable, .. }
        | SchemaNode::AllOf { nullable, .. }
        | SchemaNode::OneOf { nullable, .. }
        | SchemaNode::AnyOf { nullable, .. } => *nullable = false,
    }
    item
}

fn compact_blank_lines(input: &str) -> String {
    input
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}
