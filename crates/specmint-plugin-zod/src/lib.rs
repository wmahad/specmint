use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;
use specmint::adapter::{
    Discriminator, EnumValue, LengthBounds, MemberTag, NumberBounds, PrimitiveKind, SchemaMap,
    SchemaNode,
};

use specmint::config::{
    AffixNamingPatch, AffixNamingRule, CaseStyle, Config, OutputConfig, PluginOutput,
};
use specmint::cycles::{CycleKind, Cycles};
use specmint::error::Result;
use specmint::naming::{
    Naming, apply_affix_rule, apply_affix_rule_with_suffix, property_key, quote, regex_literal,
};
use specmint::plugin::{OutputFile, Plugin, PluginContext};
use specmint_plugin_ts::{SchemaTypeNames, TsOptions, TsPlugin};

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

    fn schema_name_for(&self, naming: &Naming, schema_name: &str) -> String {
        apply_affix_rule_with_suffix(
            &naming.schema_value_base(schema_name),
            &naming.schema_dedupe_suffix(schema_name),
            &default_naming().apply_patch(&self.naming),
        )
    }

    fn is_mini(&self, output: &OutputConfig) -> bool {
        specmint::write::import_specifier(output, &self.import_path) == ZOD_PACKAGE_PATHS[1]
    }

    fn type_annotation(&self, output: &OutputConfig) -> &'static str {
        if self.is_mini(output) {
            "z.ZodMiniType"
        } else {
            "z.ZodType"
        }
    }

    fn import_line(&self, output: &OutputConfig) -> String {
        let path = specmint::write::import_specifier(output, &self.import_path);
        if ZOD_PACKAGE_PATHS.contains(&path.as_str()) {
            format!("import * as z from {};", quote(&path))
        } else {
            format!("import {{ z }} from {};", quote(&path))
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

    fn warnings(&self, ctx: &PluginContext<'_>, selected: &[&str]) -> Result<Vec<String>> {
        let ts_name = TsPlugin.name();
        if !ctx.config.plugins.is_on(ts_name) || selected.contains(&ts_name) {
            return Ok(Vec::new());
        }
        let cycles = Cycles::new(&ctx.spec.schemas);
        if annotated_components(&ctx.spec.schemas, &cycles).is_empty() {
            return Ok(Vec::new());
        }
        let options = ZodOptions::from_config(ctx.config)?;
        let ts = TsOptions::from_config(ctx.config)?;
        Ok(vec![format!(
            "{} imports its cycle types from {}, which the `{ts_name}` plugin writes, but `{ts_name}` is not in this run. Generate {} too or the import will not resolve",
            options.output.path, ts.output.path, ts.output.path
        )])
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = ZodOptions::from_config(ctx.config)?;
        let body = render_zod(ctx, &options)?;
        Ok(vec![OutputFile {
            relative_path: PathBuf::from(options.output.path),
            contents: body,
        }])
    }
}

fn annotated_components<'s>(schemas: &'s SchemaMap, cycles: &Cycles<'_>) -> Vec<&'s str> {
    schemas
        .keys()
        .map(String::as_str)
        .filter(|name| cycles.is_circular_without_objects(name))
        .collect()
}

fn render_zod(plugin: &PluginContext<'_>, zod: &ZodOptions) -> Result<String> {
    let spec = plugin.spec;
    let naming = plugin.naming;
    let output = &plugin.config.output;
    let ts = TsOptions::from_config(plugin.config)?;
    let styles = ts.styles()?;
    let type_names = SchemaTypeNames::new(naming, &styles, &spec.schemas);
    let cycles = Cycles::new(&spec.schemas);
    let annotated = annotated_components(&spec.schemas, &cycles);

    let mut taken: HashSet<String> = HashSet::new();
    for name in spec.schemas.keys() {
        taken.insert(zod.schema_name_for(naming, name));
        if zod.inferred {
            taken.insert(inferred_type_name(&naming.schema_value_name(name)));
        }
    }
    let mut local_names: HashMap<&str, String> = HashMap::new();
    for name in &annotated {
        let mut local = type_names.reference_type_name(name);
        while !taken.insert(local.clone()) {
            local.push_str("Type");
        }
        local_names.insert(name, local);
    }
    let local_name = |name: &str| local_names[name].as_str();

    let mut out = String::new();
    let _ = writeln!(out, "{}", zod.import_line(output));
    let types_on = plugin.config.plugins.is_on(TsPlugin.name());
    if !annotated.is_empty() && types_on {
        let names = annotated
            .iter()
            .map(|name| {
                let exported = type_names.reference_type_name(name);
                if exported == local_name(name) {
                    exported
                } else {
                    format!("{exported} as {}", local_name(name))
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            out,
            "import type {{ {names} }} from '{}';",
            ts.import_path(output)
        );
    } else if !annotated.is_empty() {
        out.push('\n');
        let local_ref = |name: &str| {
            if annotated.contains(&name) {
                local_name(name).to_string()
            } else {
                format!("z.infer<typeof {}>", zod.schema_name_for(naming, name))
            }
        };
        let local_types =
            SchemaTypeNames::new(naming, &styles, &spec.schemas).with_ref_renderer(&local_ref);
        for name in &annotated {
            let _ = writeln!(
                out,
                "type {} = {};",
                local_name(name),
                local_types.type_expression(&spec.schemas[*name])?
            );
        }
    }
    out.push('\n');

    for (name, schema) in &spec.schemas {
        let zod_name = zod.schema_name_for(naming, name);
        let ctx = ZodCtx {
            naming,
            zod,
            mini: zod.is_mini(output),
            cycles: &cycles,
            component: name,
            in_getter: false,
            inlined: None,
        };
        let expr = schema_to_zod(schema, ctx)?;
        let annotation = if annotated.contains(&name.as_str()) {
            format!(": {}<{}>", zod.type_annotation(output), local_name(name))
        } else {
            String::new()
        };
        let _ = writeln!(out, "export const {zod_name}{annotation} = {expr};");
        if zod.inferred {
            let type_name = inferred_type_name(&naming.schema_value_name(name));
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
    mini: bool,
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
            ref_expr(name, "", ctx)
        }
        SchemaNode::Primitive {
            primitive,
            format,
            constraints,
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
                        let lengths = length_checks(constraints.length);
                        let pattern = constraints
                            .pattern
                            .as_deref()
                            .map(|pattern| {
                                format!(".regex({})", regex_source(pattern, ctx.zod.regex_type))
                            })
                            .unwrap_or_default();
                        format!("{base}{lengths}{pattern}")
                    }
                },
                PrimitiveKind::Integer | PrimitiveKind::Number => {
                    let base = match (primitive, coerce.numbers) {
                        (PrimitiveKind::Integer, true) => "z.coerce.number().int()",
                        (PrimitiveKind::Integer, false) => "z.int()",
                        (_, true) => "z.coerce.number()",
                        (_, false) => "z.number()",
                    };
                    format!("{base}{}", number_checks(constraints.number))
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
                    format!("z.literal({})", quote(strings[0]))
                } else {
                    let lit = strings
                        .iter()
                        .map(|s| quote(s))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("z.enum([{lit}])")
                }
            } else {
                let parts: Vec<String> = values
                    .iter()
                    .map(|v| match v {
                        EnumValue::String(s) => format!("z.literal({})", quote(s)),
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
            length,
            nullable,
            ..
        } => {
            let inner = schema_to_zod(items, ctx)?;
            let mut expr = format!("z.array({inner}){}", length_checks(*length));
            if *nullable {
                expr = format!("{expr}.nullable()");
            }
            expr
        }
        SchemaNode::Object { .. } => object_to_zod(schema, ObjectStyle::Open, ctx)?,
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
        }
        | SchemaNode::AnyOf {
            items,
            nullable,
            discriminator,
        } => {
            if items.is_empty() {
                return Ok("z.never()".into());
            }
            let tags = member_tags(items, discriminator.as_ref(), &ctx);
            let kind = union_kind(schema, &tags, &ctx);
            let parts = items
                .iter()
                .zip(&tags)
                .map(|(item, tag)| match (item, tag, discriminator) {
                    (SchemaNode::Ref { name }, MemberTag::Narrow(values), Some(discriminator))
                        if extendable(item, &ctx) =>
                    {
                        Ok(tagged_member(name, item, discriminator, values, kind, ctx))
                    }
                    _ => match kind {
                        UnionKind::StrictUnion => strict_member(item, ctx),
                        _ => schema_to_zod(item, ctx),
                    },
                })
                .collect::<Result<Vec<_>>>()?;
            let members = parts.join(", ");
            let mut expr = match kind {
                _ if parts.len() == 1 => members,
                UnionKind::Discriminated(property) => {
                    format!("z.discriminatedUnion({}, [{members}])", quote(property))
                }
                UnionKind::Xor => format!("z.xor([{members}])"),
                UnionKind::StrictUnion | UnionKind::Union => format!("z.union([{members}])"),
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ObjectStyle {
    Open,
    Strict,
}

fn object_to_zod(schema: &SchemaNode, style: ObjectStyle, ctx: ZodCtx<'_>) -> Result<String> {
    let SchemaNode::Object {
        properties,
        required,
        additional_properties,
        nullable,
        ..
    } = schema
    else {
        return schema_to_zod(schema, ctx);
    };
    let mut fields = Vec::new();
    for (prop, prop_schema) in properties {
        let in_cycle = ctx.cycles.property_kind(ctx.component, prop_schema) != CycleKind::None;
        let field_ctx = ZodCtx {
            in_getter: ctx.in_getter || in_cycle,
            ..ctx
        };
        let mut field = schema_to_zod(prop_schema, field_ctx)?;
        if !required.iter().any(|r| r == prop) {
            field = format!("{field}.optional()");
        }
        let key = property_key(prop);
        if in_cycle {
            fields.push(format!("  get {key}() {{ return {field}; }}"));
        } else {
            fields.push(format!("  {key}: {field}"));
        }
    }
    let constructor = match style {
        ObjectStyle::Open => "z.object",
        ObjectStyle::Strict => "z.strictObject",
    };
    let mut expr = format!("{constructor}({{\n{}\n}})", fields.join(",\n"));
    if let Some(ap) = additional_properties {
        let ap_expr = schema_to_zod(ap, ctx)?;
        expr = format!("{expr}.catchall({ap_expr})");
    }
    if *nullable {
        expr = format!("{expr}.nullable()");
    }
    Ok(expr)
}

fn ref_expr(name: &str, method: &str, ctx: ZodCtx<'_>) -> String {
    let zod_name = ctx.zod.schema_name_for(ctx.naming, name);
    lazy(format!("{zod_name}{method}"), ctx)
}

fn lazy(expression: String, ctx: ZodCtx<'_>) -> String {
    if ctx.in_getter {
        expression
    } else {
        format!("z.lazy(() => {expression})")
    }
}

fn length_checks(length: LengthBounds) -> String {
    [("min", length.min), ("max", length.max)]
        .into_iter()
        .filter_map(|(check, bound)| bound.map(|bound| format!(".{check}({bound})")))
        .collect()
}

fn number_checks(bounds: NumberBounds) -> String {
    [
        ("min", bounds.minimum),
        ("max", bounds.maximum),
        ("gt", bounds.exclusive_minimum),
        ("lt", bounds.exclusive_maximum),
    ]
    .into_iter()
    .filter_map(|(check, bound)| bound.map(|bound| format!(".{check}({bound})")))
    .collect()
}

fn regex_source(pattern: &str, regex_type: RegexType) -> String {
    match regex_type {
        RegexType::Literal => regex_literal(pattern),
        RegexType::Constructor => format!("new RegExp({})", quote(pattern)),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UnionKind<'s> {
    Discriminated(&'s str),
    Xor,
    StrictUnion,
    Union,
}

fn member_tags(
    items: &[SchemaNode],
    discriminator: Option<&Discriminator>,
    ctx: &ZodCtx<'_>,
) -> Vec<MemberTag> {
    items
        .iter()
        .map(|item| MemberTag::of(discriminator, item, ctx.cycles.schemas()))
        .collect()
}

fn union_kind<'s>(schema: &'s SchemaNode, tags: &[MemberTag], ctx: &ZodCtx<'s>) -> UnionKind<'s> {
    let (items, discriminator, exclusive) = match schema {
        SchemaNode::OneOf {
            items,
            discriminator,
            ..
        } => (items, discriminator, true),
        SchemaNode::AnyOf {
            items,
            discriminator,
            ..
        } => (items, discriminator, false),
        _ => return UnionKind::Union,
    };
    if let Some(discriminator) = discriminator {
        let property = discriminator.property_name.as_str();
        let discriminable = |(item, tag): (&'s SchemaNode, &MemberTag)| match tag {
            MemberTag::Free => {
                object_arm(item, ctx).is_some_and(|arm| arm.discriminates(property, ctx))
            }
            MemberTag::Narrow(_) => extendable(item, ctx),
            MemberTag::Conflict(_) => false,
        };
        if items.iter().zip(tags).all(discriminable) {
            return UnionKind::Discriminated(property);
        }
    }
    if !exclusive {
        return UnionKind::Union;
    }
    match ctx.zod.one_of_type {
        OneOfType::Xor => UnionKind::Xor,
        OneOfType::Union => UnionKind::StrictUnion,
    }
}

fn extendable<'s>(item: &'s SchemaNode, ctx: &ZodCtx<'s>) -> bool {
    matches!(item, SchemaNode::Ref { .. })
        && object_arm(item, ctx).is_some_and(|arm| !arm.nullable())
}

fn tagged_member(
    name: &str,
    item: &SchemaNode,
    discriminator: &Discriminator,
    values: &[EnumValue],
    kind: UnionKind<'_>,
    ctx: ZodCtx<'_>,
) -> String {
    let literals: Vec<String> = values.iter().map(EnumValue::literal).collect();
    let literal = match literals.as_slice() {
        [one] => format!("z.literal({one})"),
        many => format!("z.literal([{}])", many.join(", ")),
    };
    let shape = format!(
        "{{ {}: {literal} }}",
        property_key(&discriminator.property_name)
    );
    if ctx.mini {
        let base = ctx.zod.schema_name_for(ctx.naming, name);
        return lazy(format!("z.extend({base}, {shape})"), ctx);
    }
    let strict =
        kind == UnionKind::StrictUnion && object_arm(item, &ctx).is_some_and(|arm| arm.closed());
    let strictness = if strict { ".strict()" } else { "" };
    ref_expr(name, &format!(".extend({shape}){strictness}"), ctx)
}

struct ObjectArm<'s> {
    object: &'s SchemaNode,
    via_ref: Option<&'s str>,
}

impl<'s> ObjectArm<'s> {
    fn nullable(&self) -> bool {
        matches!(self.object, SchemaNode::Object { nullable: true, .. })
    }

    fn discriminates(&self, property: &str, ctx: &ZodCtx<'s>) -> bool {
        let SchemaNode::Object { properties, .. } = self.object else {
            return false;
        };
        !self.nullable()
            && properties
                .get(property)
                .and_then(|property| resolve(property, ctx))
                .is_some_and(|property| matches!(property, SchemaNode::Enum { .. }))
    }

    fn closed(&self) -> bool {
        matches!(
            self.object,
            SchemaNode::Object {
                additional_properties: None,
                ..
            }
        )
    }
}

fn object_arm<'s>(item: &'s SchemaNode, ctx: &ZodCtx<'s>) -> Option<ObjectArm<'s>> {
    let via_ref = match item {
        SchemaNode::Ref { name } if ctx.cycles.is_circular(name) => return None,
        SchemaNode::Ref { name } => Some(name.as_str()),
        _ => None,
    };
    resolve(item, ctx)
        .filter(|object| matches!(object, SchemaNode::Object { .. }))
        .map(|object| ObjectArm { object, via_ref })
}

fn resolve<'s>(schema: &'s SchemaNode, ctx: &ZodCtx<'s>) -> Option<&'s SchemaNode> {
    match schema {
        SchemaNode::Ref { name } => ctx.cycles.resolved_schema(name).map(|(_, target)| target),
        other => Some(other),
    }
}

fn strict_member(item: &SchemaNode, ctx: ZodCtx<'_>) -> Result<String> {
    match object_arm(item, &ctx).filter(ObjectArm::closed) {
        Some(ObjectArm { via_ref: None, .. }) => object_to_zod(item, ObjectStyle::Strict, ctx),
        Some(
            arm @ ObjectArm {
                via_ref: Some(name),
                ..
            },
        ) if !arm.nullable() => Ok(ref_expr(name, ".strict()", ctx)),
        _ => schema_to_zod(item, ctx),
    }
}
