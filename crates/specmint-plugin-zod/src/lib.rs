use std::fmt::Write as _;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;
use specmint::adapter::{Discriminator, EnumValue, ParsedSpec, PrimitiveKind, SchemaNode};

use specmint::config::{AffixNamingPatch, AffixNamingRule, CaseStyle, Config, PluginOutput};
use specmint::cycles::{CycleKind, Cycles};
use specmint::error::Result;
use specmint::naming::{Naming, apply_affix_rule};
use specmint::plugin::{OutputFile, Plugin, PluginContext};

pub struct ZodPlugin;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ZodOptions {
    #[serde(default = "default_output")]
    pub output: PluginOutput,
    #[serde(default = "default_import_path")]
    pub import_path: String,
    #[serde(default)]
    pub inferred: bool,
    #[serde(default)]
    pub naming: AffixNamingPatch,
    #[serde(default)]
    pub coercion: Coercion,
    #[serde(default)]
    pub guid_type: GuidType,
    #[serde(default)]
    pub regex_type: RegexType,
    #[serde(default)]
    pub one_of_type: OneOfType,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(untagged)]
pub enum Coercion {
    All(bool),
    Pick(CoercionPick),
}

impl Default for Coercion {
    fn default() -> Self {
        Self::All(false)
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CoercionPick {
    #[serde(default)]
    pub dates: bool,
    #[serde(default)]
    pub strings: bool,
    #[serde(default)]
    pub numbers: bool,
}

impl Coercion {
    fn pick(self) -> CoercionPick {
        match self {
            Self::All(all) => CoercionPick {
                dates: all,
                strings: all,
                numbers: all,
            },
            Self::Pick(pick) => pick,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum GuidType {
    #[default]
    Uuid,
    Guid,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RegexType {
    #[default]
    Literal,
    Constructor,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OneOfType {
    #[default]
    Union,
    Xor,
}

fn default_naming() -> AffixNamingRule {
    AffixNamingRule {
        case: CaseStyle::CamelCase,
        prefix: String::new(),
        suffix: "Schema".into(),
    }
}

fn default_output() -> PluginOutput {
    PluginOutput::new("zod.ts")
}

const ZOD_PACKAGE_PATHS: [&str; 2] = ["zod", "zod/mini"];

fn default_import_path() -> String {
    ZOD_PACKAGE_PATHS[0].into()
}

fn inferred_type_name(type_name: &str) -> String {
    format!("{type_name}SchemaType")
}

impl Default for ZodOptions {
    fn default() -> Self {
        Self {
            output: default_output(),
            import_path: default_import_path(),
            inferred: false,
            naming: AffixNamingPatch::default(),
            coercion: Coercion::default(),
            guid_type: GuidType::default(),
            regex_type: RegexType::default(),
            one_of_type: OneOfType::default(),
        }
    }
}

impl ZodOptions {
    pub fn from_config(config: &Config) -> Result<Self> {
        config.plugins.section_or_default(ZodPlugin.name())
    }

    pub fn schema_name(&self, type_name: &str) -> String {
        apply_affix_rule(type_name, &default_naming().apply_patch(&self.naming))
    }

    fn import_line(&self) -> String {
        let path = &self.import_path;
        if ZOD_PACKAGE_PATHS.contains(&path.as_str()) {
            format!("import * as z from '{path}';")
        } else {
            format!("import {{ z }} from '{path}';")
        }
    }
}

impl Plugin for ZodPlugin {
    fn name(&self) -> &'static str {
        "zod"
    }

    fn options_schema(&self, generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        generator.subschema_for::<ZodOptions>()
    }

    fn check_options(&self, config: &Config) -> Result<()> {
        ZodOptions::from_config(config).map(|_| ())
    }

    fn output_files(&self, config: &Config) -> Result<Vec<PathBuf>> {
        Ok(vec![PathBuf::from(
            ZodOptions::from_config(config)?.output.path,
        )])
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = ZodOptions::from_config(ctx.config)?;
        let body = render_zod(ctx.spec, ctx.naming, &options)?;
        Ok(vec![OutputFile {
            relative_path: PathBuf::from(options.output.path),
            contents: body,
        }])
    }
}

fn render_zod(spec: &ParsedSpec, naming: &Naming, zod: &ZodOptions) -> Result<String> {
    let mut out = String::new();
    let _ = writeln!(out, "{}", zod.import_line());
    out.push('\n');

    let cycles = Cycles::new(&spec.schemas);
    for (name, schema) in &spec.schemas {
        let zod_name = zod.schema_name(&naming.schema_type_name(name));
        let ctx = ZodCtx {
            naming,
            zod,
            cycles: &cycles,
            component: name,
            in_getter: false,
            inlined: None,
        };
        let expr = schema_to_zod(schema, ctx)?;
        let _ = writeln!(out, "export const {zod_name} = {expr};");
        if zod.inferred {
            let type_name = inferred_type_name(&naming.schema_type_name(name));
            let _ = writeln!(out, "export type {type_name} = z.infer<typeof {zod_name}>;");
        }
        out.push('\n');
    }

    Ok(out)
}

#[derive(Clone, Copy)]
struct ZodCtx<'a> {
    naming: &'a Naming,
    zod: &'a ZodOptions,
    cycles: &'a Cycles<'a>,
    component: &'a str,
    in_getter: bool,
    inlined: Option<&'a InlineStack<'a>>,
}

struct InlineStack<'a> {
    name: &'a str,
    outer: Option<&'a InlineStack<'a>>,
}

impl InlineStack<'_> {
    fn contains(&self, name: &str) -> bool {
        self.name == name || self.outer.is_some_and(|o| o.contains(name))
    }
}

fn inline_target<'s>(name: &str, ctx: &ZodCtx<'s>) -> Option<(&'s str, &'s SchemaNode)> {
    if !ctx.in_getter || !ctx.cycles.is_circular(name) {
        return None;
    }
    if ctx.inlined.is_some_and(|i| i.contains(name)) {
        return None;
    }
    let (name, schema) = ctx.cycles.resolved_schema(name)?;
    match schema {
        SchemaNode::Array { .. } | SchemaNode::OneOf { .. } | SchemaNode::AnyOf { .. } => {
            Some((name, schema))
        }
        _ => None,
    }
}

fn schema_to_zod(schema: &SchemaNode, ctx: ZodCtx<'_>) -> Result<String> {
    let base = match schema {
        SchemaNode::Ref { name } => {
            if let Some((target, target_schema)) = inline_target(name, &ctx) {
                let inlined = InlineStack {
                    name: target,
                    outer: ctx.inlined,
                };
                return schema_to_zod(
                    target_schema,
                    ZodCtx {
                        inlined: Some(&inlined),
                        ..ctx
                    },
                );
            }
            let zod_name = ctx.zod.schema_name(&ctx.naming.schema_type_name(name));
            if ctx.in_getter {
                zod_name
            } else {
                format!("z.lazy(() => {zod_name})")
            }
        }
        SchemaNode::Primitive {
            primitive,
            format,
            min_length,
            max_length,
            pattern,
            minimum,
            maximum,
            exclusive_minimum,
            exclusive_maximum,
            nullable,
            ..
        } => {
            let coerce = ctx.zod.coercion.pick();
            let mut expr = match primitive {
                PrimitiveKind::String => match format.as_deref() {
                    Some("date-time") => "z.iso.datetime({ offset: true })".into(),
                    Some("date") => "z.iso.date()".into(),
                    format => {
                        let base = match format {
                            Some("uuid") => match ctx.zod.guid_type {
                                GuidType::Uuid => "z.uuid()",
                                GuidType::Guid => "z.guid()",
                            },
                            Some("email") => "z.email()",
                            Some("uri") | Some("url") => "z.url()",
                            _ if coerce.strings => "z.coerce.string()",
                            _ => "z.string()",
                        };
                        let checks =
                            length_checks(*min_length, *max_length, pattern.as_deref(), ctx.zod);
                        format!("{base}{checks}")
                    }
                },
                PrimitiveKind::Integer | PrimitiveKind::Number => {
                    let base = match (primitive, coerce.numbers) {
                        (PrimitiveKind::Integer, true) => "z.coerce.number().int()",
                        (PrimitiveKind::Integer, false) => "z.int()",
                        (_, true) => "z.coerce.number()",
                        (_, false) => "z.number()",
                    };
                    let checks =
                        number_checks(*minimum, *maximum, *exclusive_minimum, *exclusive_maximum);
                    format!("{base}{checks}")
                }
                PrimitiveKind::Boolean => "z.boolean()".into(),
                PrimitiveKind::Null => "z.null()".into(),
            };
            if *nullable {
                expr = format!("{expr}.nullable()");
            }
            expr
        }
        SchemaNode::Enum {
            values, nullable, ..
        } => {
            let strings: Vec<&str> = values
                .iter()
                .filter_map(|v| match v {
                    EnumValue::String(s) => Some(s.as_str()),
                    _ => None,
                })
                .collect();
            let mut expr = if strings.len() == values.len() && !strings.is_empty() {
                if strings.len() == 1 {
                    format!("z.literal('{}')", strings[0])
                } else {
                    let lit = strings
                        .iter()
                        .map(|s| format!("'{s}'"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("z.enum([{lit}])")
                }
            } else {
                let parts: Vec<String> = values
                    .iter()
                    .map(|v| match v {
                        EnumValue::String(s) => format!("z.literal('{s}')"),
                        EnumValue::Number(n) => format!("z.literal({n})"),
                        EnumValue::Bool(b) => format!("z.literal({b})"),
                        EnumValue::Null => "z.null()".into(),
                    })
                    .collect();
                if parts.is_empty() {
                    "z.never()".into()
                } else if parts.len() == 1 {
                    parts[0].clone()
                } else {
                    format!("z.union([{}])", parts.join(", "))
                }
            };
            if *nullable {
                expr = format!("{expr}.nullable()");
            }
            expr
        }
        SchemaNode::Array {
            items,
            min_items,
            max_items,
            nullable,
            ..
        } => {
            let inner = schema_to_zod(items, ctx)?;
            let checks = length_checks(*min_items, *max_items, None, ctx.zod);
            let mut expr = format!("z.array({inner}){checks}");
            if *nullable {
                expr = format!("{expr}.nullable()");
            }
            expr
        }
        SchemaNode::Object {
            properties,
            required,
            additional_properties,
            nullable,
            ..
        } => {
            let mut fields = Vec::new();
            for (prop, prop_schema) in properties {
                let in_cycle =
                    ctx.cycles.property_kind(ctx.component, prop_schema) != CycleKind::None;
                let field_ctx = ZodCtx {
                    in_getter: ctx.in_getter || in_cycle,
                    ..ctx
                };
                let mut field = schema_to_zod(prop_schema, field_ctx)?;
                if !required.iter().any(|r| r == prop) {
                    field = format!("{field}.optional()");
                }
                if in_cycle {
                    fields.push(format!("  get {prop}() {{ return {field}; }}"));
                } else {
                    fields.push(format!("  {prop}: {field}"));
                }
            }
            let mut expr = format!("z.object({{\n{}\n}})", fields.join(",\n"));
            if let Some(ap) = additional_properties {
                let ap_expr = schema_to_zod(ap, ctx)?;
                expr = format!("{expr}.catchall({ap_expr})");
            }
            if *nullable {
                expr = format!("{expr}.nullable()");
            }
            expr
        }
        SchemaNode::AllOf { items, nullable } => {
            if items.is_empty() {
                return Ok("z.unknown()".into());
            }
            let mut expr = schema_to_zod(&items[0], ctx)?;
            for item in items.iter().skip(1) {
                let next = schema_to_zod(item, ctx)?;
                expr = format!("z.intersection({expr}, {next})");
            }
            if *nullable {
                expr = format!("{expr}.nullable()");
            }
            expr
        }
        SchemaNode::OneOf {
            items,
            nullable,
            discriminator,
        } => {
            if items.is_empty() {
                return Ok("z.never()".into());
            }
            let discriminated = discriminator
                .as_ref()
                .filter(|d| items.iter().all(|item| is_discriminable(item, d, &ctx)));
            let xor = discriminated.is_none() && ctx.zod.one_of_type == OneOfType::Xor;
            let strict = discriminated.is_none() && !xor;
            let parts = items
                .iter()
                .map(|item| {
                    if strict {
                        strict_member(item, ctx)
                    } else {
                        schema_to_zod(item, ctx)
                    }
                })
                .collect::<Result<Vec<_>>>()?;
            let mut expr = if parts.len() == 1 {
                parts[0].clone()
            } else if let Some(d) = discriminated {
                format!(
                    "z.discriminatedUnion('{}', [{}])",
                    d.property_name,
                    parts.join(", ")
                )
            } else if xor {
                format!("z.xor([{}])", parts.join(", "))
            } else {
                format!("z.union([{}])", parts.join(", "))
            };
            if *nullable {
                expr = format!("{expr}.nullable()");
            }
            expr
        }
        SchemaNode::AnyOf { items, nullable } => {
            if items.is_empty() {
                return Ok("z.never()".into());
            }
            let parts: Result<Vec<_>> = items.iter().map(|i| schema_to_zod(i, ctx)).collect();
            let parts = parts?;
            let mut expr = if parts.len() == 1 {
                parts[0].clone()
            } else {
                format!("z.union([{}])", parts.join(", "))
            };
            if *nullable {
                expr = format!("{expr}.nullable()");
            }
            expr
        }
        SchemaNode::Unknown { .. } => "z.unknown()".into(),
    };
    Ok(base)
}

fn length_checks(
    min: Option<u32>,
    max: Option<u32>,
    pattern: Option<&str>,
    zod: &ZodOptions,
) -> String {
    let mut out = String::new();
    if let Some(min) = min {
        let _ = write!(out, ".min({min})");
    }
    if let Some(max) = max {
        let _ = write!(out, ".max({max})");
    }
    if let Some(pattern) = pattern {
        let _ = write!(out, ".regex({})", regex_source(pattern, zod.regex_type));
    }
    out
}

fn number_checks(
    minimum: Option<f64>,
    maximum: Option<f64>,
    exclusive_minimum: Option<f64>,
    exclusive_maximum: Option<f64>,
) -> String {
    [
        ("min", minimum),
        ("max", maximum),
        ("gt", exclusive_minimum),
        ("lt", exclusive_maximum),
    ]
    .into_iter()
    .filter_map(|(check, bound)| bound.map(|bound| format!(".{check}({bound})")))
    .collect()
}

fn regex_source(pattern: &str, regex_type: RegexType) -> String {
    match regex_type {
        RegexType::Literal => {
            let mut out = String::from("/");
            let mut escaped = false;
            for ch in pattern.chars() {
                match ch {
                    '/' if !escaped => out.push_str("\\/"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    _ => out.push(ch),
                }
                escaped = ch == '\\' && !escaped;
            }
            out.push('/');
            out
        }
        RegexType::Constructor => {
            let mut out = String::from("new RegExp('");
            for ch in pattern.chars() {
                match ch {
                    '\\' => out.push_str("\\\\"),
                    '\'' => out.push_str("\\'"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    _ => out.push(ch),
                }
            }
            out.push_str("')");
            out
        }
    }
}

fn resolve<'s>(schema: &'s SchemaNode, ctx: &ZodCtx<'s>) -> Option<&'s SchemaNode> {
    match schema {
        SchemaNode::Ref { name } => ctx.cycles.resolved_schema(name).map(|(_, target)| target),
        other => Some(other),
    }
}

fn is_discriminable(item: &SchemaNode, discriminator: &Discriminator, ctx: &ZodCtx<'_>) -> bool {
    if let SchemaNode::Ref { name } = item
        && ctx.cycles.is_circular(name)
    {
        return false;
    }
    let Some(SchemaNode::Object {
        properties,
        nullable: false,
        ..
    }) = resolve(item, ctx)
    else {
        return false;
    };
    properties
        .get(&discriminator.property_name)
        .and_then(|property| resolve(property, ctx))
        .is_some_and(|property| matches!(property, SchemaNode::Enum { .. }))
}

fn is_strictable(schema: &SchemaNode) -> bool {
    matches!(
        schema,
        SchemaNode::Object {
            additional_properties: None,
            ..
        }
    )
}

fn strict_member(item: &SchemaNode, ctx: ZodCtx<'_>) -> Result<String> {
    match item {
        SchemaNode::Object { .. } if is_strictable(item) => {
            let expr = schema_to_zod(item, ctx)?;
            Ok(expr.replacen("z.object(", "z.strictObject(", 1))
        }
        SchemaNode::Ref { name }
            if !ctx.cycles.is_circular(name)
                && resolve(item, &ctx).is_some_and(|target| {
                    is_strictable(target)
                        && matches!(
                            target,
                            SchemaNode::Object {
                                nullable: false,
                                ..
                            }
                        )
                }) =>
        {
            let zod_name = ctx.zod.schema_name(&ctx.naming.schema_type_name(name));
            if ctx.in_getter {
                Ok(format!("{zod_name}.strict()"))
            } else {
                Ok(format!("z.lazy(() => {zod_name}.strict())"))
            }
        }
        _ => schema_to_zod(item, ctx),
    }
}
