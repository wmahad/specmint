use std::fmt::Write as _;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;
use specmint::adapter::{EnumValue, ParsedSpec, PrimitiveKind, SchemaNode};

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
            nullable,
            ..
        } => {
            let mut expr = match primitive {
                PrimitiveKind::String => match format.as_deref() {
                    Some("uuid") => "z.uuid()".into(),
                    Some("email") => "z.email()".into(),
                    Some("uri") | Some("url") => "z.url()".into(),
                    Some("date-time") => "z.iso.datetime({ offset: true })".into(),
                    Some("date") => "z.iso.date()".into(),
                    _ => "z.string()".into(),
                },
                PrimitiveKind::Integer => "z.int()".into(),
                PrimitiveKind::Number => "z.number()".into(),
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
            items, nullable, ..
        } => {
            let inner = schema_to_zod(items, ctx)?;
            let mut expr = format!("z.array({inner})");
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
            items, nullable, ..
        }
        | SchemaNode::AnyOf { items, nullable } => {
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
