mod operations;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::hash::Hash;
use std::path::PathBuf;

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::Deserialize;
use specmint::adapter::{
    Discriminator, EnumValue, LengthBounds, MemberTag, NumberBounds, ParsedSpec, PrimitiveKind,
    SchemaMap, SchemaNode,
};

use specmint::config::{
    AffixNamingPatch, AffixNamingRule, CaseStyle, Config, Mapped, OutputConfig, PluginOutput,
    TypeMapping, UnknownType,
};
use specmint::cycles::{CycleKind, Cycles, collect_refs};
use specmint::error::{Error, Result};
use specmint::naming::{
    Declaration, Naming, Scope, Slot, apply_affix_rule, apply_affix_rule_with_suffix, object_key,
    quote, regex_literal,
};
use specmint::plugin::{OutputFile, Plugin, PluginContext};
use specmint::write::check_file_path;
use specmint_plugin_ts::{
    BodyShape, EnumShape, OperationTypes, SchemaTypeNames, TsOptions, TsPlugin, blob_schema_names,
    request_body_without_read_only,
};

use operations::{Entry, Shape, Value, operation_entries};
pub use operations::{OperationSchemaNames, StatusSchemas, operation_schema_names};

pub struct ZodPlugin;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ZodOptions {
    #[serde(default = "default_output")]
    pub output: PluginOutput,
    #[serde(default)]
    pub import_path: Option<String>,
    #[serde(default)]
    pub mini: bool,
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
    #[serde(default)]
    pub compile: Compile,
    #[serde(default)]
    pub type_guards: TypeGuards,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(untagged)]
pub enum Compile {
    All(bool),
    Options(CompileOptions),
}

impl Default for Compile {
    fn default() -> Self {
        Self::All(false)
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CompileOptions {
    #[serde(default)]
    pub strict: bool,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(untagged)]
pub enum TypeGuards {
    All(bool),
    Pick(TypeGuardsPick),
}

impl Default for TypeGuards {
    fn default() -> Self {
        Self::All(false)
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TypeGuardsPick {
    #[serde(default = "yes")]
    pub is: bool,
    #[serde(default = "yes")]
    pub assert: bool,
}

impl Default for TypeGuardsPick {
    fn default() -> Self {
        Self {
            is: true,
            assert: true,
        }
    }
}

fn yes() -> bool {
    true
}

impl TypeGuards {
    fn pick(self) -> TypeGuardsPick {
        match self {
            Self::All(all) => TypeGuardsPick {
                is: all,
                assert: all,
            },
            Self::Pick(pick) => pick,
        }
    }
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

const RESERVED_NAMES: [&str; 4] = ["z", "Blob", "Record", "RegExp"];

const PROTOTYPE_KEY: &str = "__proto__";

const ZOD_PATH: &str = "zod";
const ZOD_MINI_PATH: &str = "zod/mini";

fn inferred_type_name(type_name: &str) -> String {
    format!("{type_name}SchemaType")
}

impl Default for ZodOptions {
    fn default() -> Self {
        Self {
            output: default_output(),
            import_path: None,
            mini: false,
            inferred: false,
            naming: AffixNamingPatch::default(),
            coercion: Coercion::default(),
            guid_type: GuidType::default(),
            regex_type: RegexType::default(),
            one_of_type: OneOfType::default(),
            compile: Compile::default(),
            type_guards: TypeGuards::default(),
        }
    }
}

struct GuardNames {
    is: Option<String>,
    assert: Option<String>,
}

impl ZodOptions {
    pub fn from_config(config: &Config) -> Result<Self> {
        let options: Self = config.plugins.section_or_default(ZodPlugin.name())?;
        if options.mini && options.import_path() == ZOD_PATH {
            return Err(Error::config(
                "plugins.zod: `mini: true` writes the functional forms of zod/mini, such as z.catchall and z.extend, which `zod` does not export; import from `zod/mini`, or set mini to false",
            ));
        }
        check_file_path(ZodPlugin.name(), &options.output.path)?;
        Ok(options)
    }

    fn import_path(&self) -> &str {
        self.import_path
            .as_deref()
            .unwrap_or(if self.mini { ZOD_MINI_PATH } else { ZOD_PATH })
    }

    fn guard_names(&self, naming: &Naming, schema_name: &str) -> GuardNames {
        let pick = self.type_guards.pick();
        let type_name = naming.schema_type_name(schema_name);
        GuardNames {
            is: pick.is.then(|| format!("is{type_name}")),
            assert: pick.assert.then(|| format!("assert{type_name}")),
        }
    }

    fn compiled(&self, expr: String) -> String {
        match self.compile {
            Compile::All(false) => expr,
            Compile::Options(CompileOptions { strict: true }) => {
                format!("z.compile({expr}, {{ strict: true }})")
            }
            _ => format!("z.compile({expr})"),
        }
    }

    fn compiles(&self) -> bool {
        self.compile != Compile::All(false)
    }

    pub fn schema_name(&self, type_name: &str) -> String {
        apply_affix_rule(type_name, &default_naming().apply_patch(&self.naming))
    }

    fn affixed(&self, base: &str, dedupe: &str) -> String {
        apply_affix_rule_with_suffix(base, dedupe, &default_naming().apply_patch(&self.naming))
    }

    fn schema_name_for(&self, naming: &Naming, schema_name: &str) -> String {
        apply_affix_rule_with_suffix(
            &naming.schema_value_base(schema_name),
            &naming.schema_dedupe_suffix(schema_name),
            &default_naming().apply_patch(&self.naming),
        )
    }

    fn is_mini(&self, output: &OutputConfig) -> bool {
        self.mini || specmint::write::import_specifier(output, self.import_path()) == ZOD_MINI_PATH
    }

    fn type_annotation(&self, output: &OutputConfig) -> &'static str {
        if self.is_mini(output) {
            "z.ZodMiniType"
        } else {
            "z.ZodType"
        }
    }

    fn import_line(&self, output: &OutputConfig) -> String {
        let path = specmint::write::import_specifier(output, self.import_path());
        if [ZOD_PATH, ZOD_MINI_PATH].contains(&path.as_str()) {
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

    fn declared_names(&self, ctx: &PluginContext<'_>) -> Result<Vec<Declaration>> {
        let options = ZodOptions::from_config(ctx.config)?;
        let scope = Scope::File(options.output.path.clone());
        let mut declarations: Vec<Declaration> = RESERVED_NAMES
            .iter()
            .map(|name| Declaration::new(scope.clone(), *name, Slot::Reserved))
            .collect();
        for name in ctx.spec.schemas.keys() {
            let slot = Slot::Schema(name.clone());
            declarations.push(Declaration::new(
                scope.clone(),
                options.schema_name_for(ctx.naming, name),
                slot.clone(),
            ));
            if options.inferred {
                declarations.push(Declaration::new(
                    scope.clone(),
                    inferred_type_name(&ctx.naming.schema_value_name(name)),
                    slot.clone(),
                ));
            }
            let guards = options.guard_names(ctx.naming, name);
            for guard in guards.is.into_iter().chain(guards.assert) {
                declarations.push(Declaration::new(scope.clone(), guard, slot.clone()));
            }
        }
        let twins = request_twins(ctx.naming, ctx.spec, &options);
        for twin in twins.values() {
            declarations.push(Declaration::new(
                scope.clone(),
                &twin.name,
                twin.slot.clone(),
            ));
        }
        let operation_types = OperationTypes::new(ctx.naming, ctx.spec);
        for (index, types) in operation_types.iter().enumerate() {
            for Entry {
                name,
                slot,
                type_name,
                ..
            } in operation_entries(ctx.naming, &options, index, types, &twins)
            {
                if options.inferred {
                    declarations.push(Declaration::new(
                        scope.clone(),
                        inferred_type_name(&type_name),
                        slot.clone(),
                    ));
                }
                declarations.push(Declaration::new(scope.clone(), name, slot));
            }
        }
        Ok(declarations)
    }

    fn output_files(&self, config: &Config) -> Result<Vec<PathBuf>> {
        Ok(vec![PathBuf::from(
            ZodOptions::from_config(config)?.output.path,
        )])
    }

    fn warnings(&self, ctx: &PluginContext<'_>, selected: &[&str]) -> Result<Vec<String>> {
        let options = ZodOptions::from_config(ctx.config)?;
        let findings = render_zod(ctx, &options)
            .map(|(_, findings)| findings)
            .unwrap_or_default();
        let path = &options.output.path;
        let mut uncompiled: IndexMap<Refusal, Vec<String>> = IndexMap::new();
        let mut warnings: Vec<String> = findings
            .into_iter()
            .filter_map(|finding| match finding {
                Finding::OpenUnion(name) => Some(format!(
                    "{name} has a oneOf in an allOf whose other parts are not plain objects, so {path} writes its members open: it accepts a value that matches more than one of them"
                )),
                Finding::RecursiveUnion { schema, target } => Some(format!(
                    "{schema} has {target} in an allOf, a recursive oneOf that {path} cannot merge the other allOf parts into, so its strict members can reject a valid value with their keys"
                )),
                Finding::OpenMember { schema, member, reason } => Some(format!(
                    "{schema} has a oneOf whose member {member} {reason}, so {path} writes that member open: it accepts keys no member declares and a value that matches more than one member"
                )),
                Finding::SharedTag { schema, property, tag } => Some(format!(
                    "{schema} has more than one member whose {property} can be {tag}, which z.discriminatedUnion rejects, so {path} writes it as a union without the discriminator"
                )),
                Finding::Uncompiled { schema, refusal } => {
                    uncompiled.entry(refusal).or_default().push(schema);
                    None
                }
            })
            .collect();
        warnings.extend(uncompiled.iter().map(|(refusal, names)| {
            let one = names.len() == 1;
            format!(
                "{} {}, which z.compile cannot compile, so {path} leaves {} uncompiled",
                listed(names),
                refusal.wording(one),
                if one { "it" } else { "them" }
            )
        }));
        if options.coercion.pick().dates
            && ctx.config.adapter.date_type == specmint::config::DateType::String
        {
            warnings.push(format!(
                "zod.coercion.dates coerces only values typed Date, so with adapter.dateType `string` {path} keeps checking date-times as ISO strings; set adapter.dateType to `date` to parse them into Date"
            ));
        }
        warnings.extend(
            ctx.spec
                .schemas
                .iter()
                .filter(|(_, schema)| has_proto_property(schema))
                .map(|(name, _)| {
                    format!(
                        "{name} has a property named `__proto__`, which zod drops, so {path} neither checks it nor returns it from parse"
                    )
                }),
        );
        let ts_name = TsPlugin.name();
        if !ctx.config.plugins.is_on(ts_name) || selected.contains(&ts_name) {
            return Ok(warnings);
        }
        let cycles = Cycles::new(&ctx.spec.schemas);
        let ts = TsOptions::from_config(ctx.config)?;
        let styles = ts.styles()?;
        let type_names = SchemaTypeNames::new(ctx.naming, &styles, &ctx.spec.schemas);
        let declares = |name: &str| reaches_ts_enum(name, &ctx.spec.schemas, &type_names);
        if annotated_components(&ctx.spec.schemas, &cycles, declares)
            .iter()
            .all(|name| declares(name))
        {
            return Ok(warnings);
        }
        warnings.push(format!(
            "{} imports its cycle types from {}, which the `{ts_name}` plugin writes, but `{ts_name}` is not in this run. Generate {} too or the import will not resolve",
            options.output.path, ts.output.path, ts.output.path
        ));
        Ok(warnings)
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = ZodOptions::from_config(ctx.config)?;
        let (body, _) = render_zod(ctx, &options)?;
        Ok(vec![OutputFile {
            relative_path: PathBuf::from(options.output.path),
            contents: body,
        }])
    }
}

fn listed(names: &[String]) -> String {
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.join(""),
    }
}

fn has_proto_property(schema: &SchemaNode) -> bool {
    match schema {
        SchemaNode::Object {
            properties,
            additional_properties,
            ..
        } => {
            properties.contains_key(PROTOTYPE_KEY)
                || properties.values().any(has_proto_property)
                || additional_properties
                    .as_deref()
                    .is_some_and(has_proto_property)
        }
        SchemaNode::Array { items, .. } => has_proto_property(items),
        SchemaNode::AllOf { items, .. }
        | SchemaNode::OneOf { items, .. }
        | SchemaNode::AnyOf { items, .. } => items.iter().any(has_proto_property),
        _ => false,
    }
}

fn reaches_ts_enum(name: &str, schemas: &SchemaMap, type_names: &SchemaTypeNames<'_>) -> bool {
    let mut seen: HashSet<String> = HashSet::new();
    let mut pending = vec![name.to_string()];
    while let Some(name) = pending.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        if type_names.enum_shape(&name) == Some(EnumShape::TsEnum) {
            return true;
        }
        if let Some(schema) = schemas.get(&name) {
            pending.extend(collect_refs(schema));
        }
    }
    false
}

type Twins = IndexMap<String, Twin>;

struct Twin {
    name: String,
    slot: Slot,
}

fn request_twins(naming: &Naming, spec: &ParsedSpec, zod: &ZodOptions) -> Twins {
    let pick = zod.coercion.pick();
    if !pick.strings && !pick.numbers {
        return Twins::new();
    }
    let roots = spec.operations.iter().flat_map(|operation| {
        operation
            .parameters
            .iter()
            .map(|parameter| &parameter.schema)
            .chain(
                operation
                    .request_content
                    .iter()
                    .filter_map(|content| content.schema.as_ref()),
            )
            .chain(operation.request_body.as_ref())
    });
    let sent = closure(roots.flat_map(collect_refs).collect(), &spec.schemas);
    spec.schemas
        .keys()
        .enumerate()
        .filter(|(_, name)| sent.contains(name.as_str()))
        .filter(|(_, name)| {
            closure(vec![(*name).clone()], &spec.schemas)
                .iter()
                .any(|reached| coerces(&spec.schemas[reached.as_str()], pick))
        })
        .map(|(position, name)| {
            let slot = Slot::operation(
                spec.operations.len() + position,
                format!("request schema of `{name}`"),
            );
            let base = format!("{}Request", naming.schema_value_base(name));
            let twin = Twin {
                name: zod.affixed(&base, &naming.dedupe(&slot)),
                slot,
            };
            (name.clone(), twin)
        })
        .collect()
}

fn closure(mut pending: Vec<String>, schemas: &SchemaMap) -> HashSet<String> {
    let mut seen = HashSet::new();
    while let Some(name) = pending.pop() {
        if let Some(schema) = schemas.get(&name)
            && seen.insert(name)
        {
            pending.extend(collect_refs(schema));
        }
    }
    seen
}

fn coerces(schema: &SchemaNode, pick: CoercionPick) -> bool {
    match schema {
        SchemaNode::Primitive {
            primitive, format, ..
        } => match primitive {
            PrimitiveKind::String => {
                pick.strings
                    && !matches!(
                        format.as_deref(),
                        Some("date-time" | "date" | "uuid" | "email" | "uri" | "url")
                    )
            }
            PrimitiveKind::Integer | PrimitiveKind::Number => pick.numbers,
            PrimitiveKind::Boolean | PrimitiveKind::Null => false,
        },
        SchemaNode::Object {
            properties,
            additional_properties,
            ..
        } => properties
            .values()
            .chain(additional_properties.as_deref())
            .any(|child| coerces(child, pick)),
        SchemaNode::Array { items, .. } => coerces(items, pick),
        SchemaNode::AllOf { items, .. }
        | SchemaNode::OneOf { items, .. }
        | SchemaNode::AnyOf { items, .. } => items.iter().any(|item| coerces(item, pick)),
        _ => false,
    }
}

fn annotated_components<'s>(
    schemas: &'s SchemaMap,
    cycles: &Cycles<'_>,
    declares: impl Fn(&str) -> bool,
) -> Vec<&'s str> {
    schemas
        .keys()
        .map(String::as_str)
        .filter(|name| {
            cycles.needs_type_annotation(name)
                || (cycles.is_circular_without_properties(name) && declares(name))
        })
        .collect()
}

#[derive(PartialEq, Eq)]
enum Finding {
    OpenUnion(String),
    RecursiveUnion {
        schema: String,
        target: String,
    },
    OpenMember {
        schema: String,
        member: String,
        reason: OpenReason,
    },
    SharedTag {
        schema: String,
        property: String,
        tag: String,
    },
    Uncompiled {
        schema: String,
        refusal: Refusal,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenReason {
    Recursive,
    Unspreadable,
}

impl std::fmt::Display for OpenReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Recursive => "is recursive",
            Self::Unspreadable => "is an allOf that cannot be merged",
        })
    }
}

fn render_zod(plugin: &PluginContext<'_>, zod: &ZodOptions) -> Result<(String, Vec<Finding>)> {
    render_zod_once(plugin, zod, &Resolved::default())
}

fn render_zod_once(
    plugin: &PluginContext<'_>,
    zod: &ZodOptions,
    resolved: &Resolved,
) -> Result<(String, Vec<Finding>)> {
    let spec = plugin.spec;
    let naming = plugin.naming;
    let output = &plugin.config.output;
    let ts = TsOptions::from_config(plugin.config)?;
    let styles = ts.styles()?;
    let type_names = SchemaTypeNames::new(naming, &styles, &spec.schemas);
    let cycles = Cycles::new(&spec.schemas);
    let types_on = plugin.config.plugins.is_on(TsPlugin.name());
    let declares = |name: &str| !types_on || reaches_ts_enum(name, &spec.schemas, &type_names);
    let annotated = annotated_components(&spec.schemas, &cycles, declares);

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

    let findings: RefCell<Vec<Finding>> = RefCell::new(Vec::new());
    let mut out = String::new();
    if spec.schemas.is_empty() && spec.operations.is_empty() {
        return Ok((out, Vec::new()));
    }
    let blobs = blob_schema_names(spec);
    let _ = writeln!(out, "{}", zod.import_line(output));
    let (imported, declared): (Vec<&str>, Vec<&str>) =
        annotated.iter().partition(|name| !declares(name));
    if !imported.is_empty() {
        let names = imported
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
            ts.import_path(output, &zod.output.path)
        );
    }
    if !declared.is_empty() {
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
        for name in &declared {
            if let Some(ty) = local_types.declaration_of(name)? {
                let _ = writeln!(
                    out,
                    "type {} = {};",
                    local_name(name),
                    local_types.print(&ty)
                );
            }
        }
    }
    out.push('\n');

    let twins = request_twins(naming, spec, zod);
    let mut refusals: HashMap<String, Refusal> = HashMap::new();
    let order = if zod.compiles() {
        dependency_order(&spec.schemas)
    } else {
        spec.schemas.keys().collect()
    };
    let originals = order.iter().map(|name| {
        let zod_name = zod.schema_name_for(naming, name);
        (*name, &spec.schemas[*name], zod_name, None)
    });
    let uncoerced = order.iter().filter_map(|name| {
        let twin = twins.get(*name)?;
        Some((*name, &spec.schemas[*name], twin.name.clone(), Some(&twins)))
    });
    for (name, schema, zod_name, request) in originals.chain(uncoerced) {
        let ctx = ZodCtx {
            naming,
            zod,
            mini: zod.is_mini(output),
            cycles: &cycles,
            component: name,
            owner: name,
            in_getter: false,
            eager_refs: false,
            binary_as_blob: blobs.contains(name),
            inlined: None,
            siblings: &[],
            findings: &findings,
            resolved,
            mapping: plugin.config.adapter.type_mapping(),
            request,
        };
        let refusal = refusal(schema, &ctx);
        let alias = matches!(schema, SchemaNode::Ref { .. });
        let refs_are_declared_first = zod.compiles() && refusal != Some(Refusal::Recursive);
        let expr = schema_to_zod(
            schema,
            ZodCtx {
                eager_refs: refs_are_declared_first,
                ..ctx
            },
        )?;
        let is_annotated = annotated.contains(&String::as_str(name));
        let annotation = if is_annotated {
            format!(": {}<{}>", zod.type_annotation(output), local_name(name))
        } else {
            String::new()
        };
        let label = match request {
            Some(_) => zod_name.clone(),
            None => name.clone(),
        };
        let expr = compile_expr(expr, refusal, alias, label, &zod_name, &mut refusals, &ctx);
        let _ = writeln!(out, "export const {zod_name}{annotation} = {expr};");
        if request.is_some() {
            out.push('\n');
            continue;
        }
        if zod.inferred {
            let type_name = inferred_type_name(&naming.schema_value_name(name));
            let _ = writeln!(out, "export type {type_name} = z.infer<typeof {zod_name}>;");
        }
        let narrows_to_annotation = is_annotated
            && !closure(vec![name.clone()], &spec.schemas)
                .iter()
                .map(|reached| &spec.schemas[reached.as_str()])
                .any(|schema| {
                    coerces(schema, zod.coercion.pick())
                        || schema.any_node(&|node| ctx.mapping.of(node).is_some())
                });
        let target = if narrows_to_annotation {
            local_name(name).to_string()
        } else {
            format!("z.input<typeof {zod_name}>")
        };
        write_guards(
            &mut out,
            zod.guard_names(naming, name),
            &zod_name,
            &target,
            ctx.mini,
        );
        out.push('\n');
    }

    let operation_types = OperationTypes::new(naming, spec);
    for (index, types) in operation_types.iter().enumerate() {
        for entry in operation_entries(naming, zod, index, types, &twins) {
            let ctx = ZodCtx {
                naming,
                zod,
                mini: zod.is_mini(output),
                cycles: &cycles,
                component: &entry.name,
                owner: &entry.name,
                in_getter: false,
                eager_refs: true,
                binary_as_blob: false,
                inlined: None,
                siblings: &[],
                findings: &findings,
                resolved,
                mapping: plugin.config.adapter.type_mapping(),
                request: None,
            };
            let expr = entry_to_zod(&entry.value, ts.strip_readonly, &twins, ctx)?;
            let refusal = entry_refusal(&entry.value, &twins, &refusals, ctx);
            let alias = is_identifier(&expr);
            let expr = compile_expr(
                expr,
                refusal,
                alias,
                entry.name.clone(),
                &entry.name,
                &mut refusals,
                &ctx,
            );
            let _ = writeln!(out, "export const {} = {expr};", entry.name);
            if zod.inferred {
                let type_name = inferred_type_name(&entry.type_name);
                let _ = writeln!(
                    out,
                    "export type {type_name} = z.infer<typeof {}>;",
                    entry.name
                );
            }
            out.push('\n');
        }
    }

    Ok((out, findings.into_inner()))
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Refusal {
    Recursive,
    Coerced,
    Exclusive,
    PrototypeKey,
}

impl Refusal {
    fn wording(self, one: bool) -> &'static str {
        match (self, one) {
            (Self::Recursive, true) => "is recursive or reaches a recursive schema",
            (Self::Recursive, false) => "are recursive or reach a recursive schema",
            (Self::Coerced, true) => "coerces its value",
            (Self::Coerced, false) => "coerce their value",
            (Self::Exclusive, true) => "is a z.xor union",
            (Self::Exclusive, false) => "are z.xor unions",
            (Self::PrototypeKey, true) => "has a property named `__proto__`",
            (Self::PrototypeKey, false) => "have a property named `__proto__`",
        }
    }
}

fn dependency_order(schemas: &SchemaMap) -> Vec<&String> {
    fn visit<'s>(
        name: &'s String,
        schemas: &'s SchemaMap,
        seen: &mut HashSet<&'s str>,
        order: &mut Vec<&'s String>,
    ) {
        if !seen.insert(name) {
            return;
        }
        for reference in collect_refs(&schemas[name]) {
            if let Some((target, _)) = schemas.get_key_value(reference.as_str()) {
                visit(target, schemas, seen, order);
            }
        }
        order.push(name);
    }
    let mut seen = HashSet::new();
    let mut order = Vec::new();
    for name in schemas.keys() {
        visit(name, schemas, &mut seen, &mut order);
    }
    order
}

fn is_identifier(expr: &str) -> bool {
    expr.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

fn compile_expr(
    expr: String,
    refusal: Option<Refusal>,
    alias: bool,
    label: String,
    zod_name: &str,
    refusals: &mut HashMap<String, Refusal>,
    ctx: &ZodCtx<'_>,
) -> String {
    if let Some(refusal) = refusal {
        refusals.insert(zod_name.to_string(), refusal);
    }
    if !ctx.zod.compiles() || alias {
        return expr;
    }
    match refusal {
        Some(refusal) => {
            ctx.report(Finding::Uncompiled {
                schema: label,
                refusal,
            });
            expr
        }
        None => ctx.zod.compiled(expr),
    }
}

fn write_guards(
    out: &mut String,
    GuardNames { is, assert }: GuardNames,
    zod_name: &str,
    target: &str,
    mini: bool,
) {
    let (validate, parse) = if mini {
        (
            format!("z.validate({zod_name}, data)"),
            format!("z.parse({zod_name}, data)"),
        )
    } else {
        (
            format!("{zod_name}.validate(data)"),
            format!("{zod_name}.parse(data)"),
        )
    };
    if let Some(is) = is {
        let _ = writeln!(
            out,
            "export const {is} = (data: unknown): data is {target} => {validate};"
        );
    }
    if let Some(assert) = assert {
        let _ = writeln!(
            out,
            "export function {assert}(data: unknown): asserts data is {target} {{\n  if (!{validate}) {{\n    {parse};\n  }}\n}}"
        );
    }
}

fn reaches_cycle(schema: &SchemaNode, ctx: &ZodCtx<'_>) -> bool {
    closure(
        collect_refs(schema).into_iter().collect(),
        ctx.cycles.schemas(),
    )
    .iter()
    .any(|name| ctx.cycles.is_circular(name))
}

fn refusal(schema: &SchemaNode, ctx: &ZodCtx<'_>) -> Option<Refusal> {
    if reaches_cycle(schema, ctx) {
        return Some(Refusal::Recursive);
    }
    root_refusal(schema, ctx)
}

fn root_refusal<'s>(schema: &'s SchemaNode, ctx: &ZodCtx<'s>) -> Option<Refusal> {
    ctx.resolved.step();
    match schema {
        SchemaNode::Ref { name } => {
            let (name, target) = ctx.cycles.resolved_schema(name)?;
            let key = (name.to_string(), ctx.request.is_some());
            once(&ctx.resolved.refusals, key, || root_refusal(target, ctx))
        }
        SchemaNode::Primitive { .. } => (ctx.mapping.of(schema).is_none()
            && coerces(schema, ctx.coercion()))
        .then_some(Refusal::Coerced),
        SchemaNode::Object { properties, .. } => properties
            .contains_key(PROTOTYPE_KEY)
            .then_some(Refusal::PrototypeKey),
        SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
            if items.len() > 1 && union_kind(schema, ctx).1 == UnionKind::Xor {
                return Some(Refusal::Exclusive);
            }
            items.iter().find_map(|item| root_refusal(item, ctx))
        }
        SchemaNode::AllOf { items, .. } => match items.as_slice() {
            [only] => root_refusal(only, ctx),
            _ => absorbing_part(items, ctx).and_then(|index| root_refusal(&items[index], ctx)),
        },
        _ => None,
    }
}

fn entry_refusal<'a>(
    value: &Value<'_>,
    twins: &'a Twins,
    refusals: &HashMap<String, Refusal>,
    ctx: ZodCtx<'a>,
) -> Option<Refusal> {
    let request = ZodCtx {
        request: Some(twins),
        ..ctx
    };
    let refused = |name: &String| refusals.get(name).copied();
    match value {
        Value::Alias(name) => refused(name),
        Value::Union(names) => names.iter().find_map(refused),
        Value::Object(fields) => fields
            .iter()
            .filter_map(|(_, name)| refused(name))
            .find(|refusal| *refusal == Refusal::Recursive),
        Value::Headers(headers) => headers
            .iter()
            .any(|header| reaches_cycle(&header.schema, &ctx))
            .then_some(Refusal::Recursive),
        Value::Schema(Shape::Plain(schema, parameter)) => {
            refusal(schema, if parameter.is_some() { &request } else { &ctx })
        }
        Value::Schema(Shape::Response(BodyShape::Schema(schema) | BodyShape::Form(schema))) => {
            refusal(schema, &ctx)
        }
        Value::Schema(Shape::Request(BodyShape::Schema(schema) | BodyShape::Form(schema))) => {
            refusal(schema, &request)
        }
        Value::Schema(_) => None,
    }
}

fn entry_to_zod<'a>(
    value: &Value<'_>,
    strip_readonly: bool,
    twins: &'a Twins,
    ctx: ZodCtx<'a>,
) -> Result<String> {
    let request = ZodCtx {
        request: Some(twins),
        ..ctx
    };
    Ok(match value {
        Value::Alias(name) => name.clone(),
        Value::Union(names) => format!("z.union([{}])", names.join(", ")),
        Value::Object(fields) => {
            let fields: Vec<String> = fields
                .iter()
                .map(|(key, name)| format!("  {}: {name}", object_key(key)))
                .collect();
            object_call(ObjectStyle::Open, &format!("\n{}\n", fields.join(",\n")))
        }
        Value::Headers(headers) => {
            let fields = headers
                .iter()
                .map(|header| {
                    let field = schema_to_zod(&header.schema, ctx)?;
                    let field = if header.required {
                        field
                    } else {
                        optional_expr(field, &ctx)
                    };
                    Ok(format!("  {}: {field}", object_key(&header.name)))
                })
                .collect::<Result<Vec<_>>>()?;
            object_call(ObjectStyle::Open, &format!("\n{}\n", fields.join(",\n")))
        }
        Value::Schema(Shape::Plain(schema, parameter)) => {
            let expr = schema_to_zod(schema, if parameter.is_some() { request } else { ctx })?;
            match parameter {
                Some(parameter) if !parameter.required => optional_expr(expr, &ctx),
                _ => expr,
            }
        }
        Value::Schema(Shape::Response(shape)) => match shape {
            BodyShape::Schema(schema) | BodyShape::Form(schema) => {
                schema_to_zod(&schema.without_write_only(), ctx)?
            }
            other => body_placeholder(*other, ctx),
        },
        Value::Schema(Shape::Request(shape)) => {
            let stripped = |schema: &SchemaNode| {
                if strip_readonly {
                    request_body_without_read_only(schema, ctx.cycles.schemas())
                } else {
                    schema.clone()
                }
            };
            match shape {
                BodyShape::Schema(schema) => schema_to_zod(&stripped(schema), request)?,
                BodyShape::Form(schema) => schema_to_zod(
                    &stripped(schema),
                    ZodCtx {
                        binary_as_blob: true,
                        ..request
                    },
                )?,
                other => body_placeholder(*other, ctx),
            }
        }
        Value::Schema(Shape::Unknown) => unknown_expr(ctx.mapping.empty_schema),
    })
}

fn body_placeholder(shape: BodyShape<'_>, ctx: ZodCtx<'_>) -> String {
    match shape {
        BodyShape::Blob => "z.instanceof(Blob)".to_string(),
        BodyShape::Text => "z.string()".to_string(),
        _ => unknown_expr(ctx.mapping.empty_schema),
    }
}

#[derive(Clone, Copy)]
struct ZodCtx<'a> {
    naming: &'a Naming,
    zod: &'a ZodOptions,
    cycles: &'a Cycles<'a>,
    component: &'a str,
    owner: &'a str,
    in_getter: bool,
    eager_refs: bool,
    binary_as_blob: bool,
    mini: bool,
    inlined: Option<&'a InlineStack<'a>>,
    siblings: &'a [&'a SchemaNode],
    findings: &'a RefCell<Vec<Finding>>,
    resolved: &'a Resolved,
    mapping: TypeMapping,
    request: Option<&'a Twins>,
}

impl ZodCtx<'_> {
    fn component_name(&self, name: &str) -> String {
        match self.request.and_then(|twins| twins.get(name)) {
            Some(twin) => twin.name.clone(),
            None => self.zod.schema_name_for(self.naming, name),
        }
    }

    fn coercion(&self) -> CoercionPick {
        match self.request {
            Some(_) => CoercionPick::default(),
            None => self.zod.coercion.pick(),
        }
    }

    fn alone(self) -> Self {
        Self {
            siblings: &[],
            ..self
        }
    }

    fn report(&self, finding: Finding) {
        let mut findings = self.findings.borrow_mut();
        if !findings.contains(&finding) {
            findings.push(finding);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Merge {
    Impossible,
    Nothing,
    Leaves,
}

#[derive(Default)]
struct Resolved {
    merges: RefCell<HashMap<String, Merge>>,
    absorbs: RefCell<HashMap<(String, bool), bool>>,
    refusals: RefCell<HashMap<(String, bool), Option<Refusal>>>,
    steps: Cell<usize>,
}

impl Resolved {
    fn step(&self) {
        self.steps.set(self.steps.get() + 1);
    }
}

fn once<K: Eq + Hash, V: Copy>(
    known: &RefCell<HashMap<K, V>>,
    key: K,
    find: impl FnOnce() -> V,
) -> V {
    if let Some(found) = known.borrow().get(&key) {
        return *found;
    }
    let found = find();
    known.borrow_mut().insert(key, found);
    found
}

struct InlineStack<'a> {
    name: &'a str,
    written: &'a str,
    outer: Option<&'a InlineStack<'a>>,
}

impl InlineStack<'_> {
    fn contains(&self, name: &str) -> bool {
        self.name == name || self.written == name || self.outer.is_some_and(|o| o.contains(name))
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
                    written: name,
                    outer: ctx.inlined,
                };
                return schema_to_zod(
                    target_schema,
                    ZodCtx {
                        owner: target,
                        inlined: Some(&inlined),
                        ..ctx
                    },
                );
            }
            if !ctx.siblings.is_empty()
                && let Some((target_name, target)) = ctx.cycles.resolved_schema(name)
                && needs_siblings(target, &ctx)
            {
                if !ctx.cycles.is_circular(name) {
                    return schema_to_zod(
                        target,
                        ZodCtx {
                            owner: target_name,
                            ..ctx
                        },
                    );
                }
                ctx.report(Finding::RecursiveUnion {
                    schema: ctx.component.to_string(),
                    target: target_name.to_string(),
                });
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
            let coerce = ctx.coercion();
            let mut expr = match primitive {
                _ if ctx.mapping.mapped(*primitive, format.as_deref()) == Some(Mapped::Date) => {
                    preprocessed(DATE_FROM_STRING, "z.date()".into())
                }
                _ if ctx.mapping.mapped(*primitive, format.as_deref()) == Some(Mapped::Bigint) => {
                    let bigint =
                        with_checks("z.bigint()".into(), bigint_checks(constraints.number), &ctx);
                    preprocessed(BIGINT_FROM_INTEGER, bigint)
                }
                PrimitiveKind::String
                    if ctx.binary_as_blob && format.as_deref() == Some("binary") =>
                {
                    "z.instanceof(Blob)".into()
                }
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
                        let mut checks = length_checks(constraints.length);
                        checks.extend(constraints.pattern.as_deref().map(|pattern| Check {
                            method: "regex",
                            mini: "regex",
                            argument: regex_source(pattern, ctx.zod.regex_type),
                        }));
                        with_checks(base.into(), checks, &ctx)
                    }
                },
                PrimitiveKind::Integer | PrimitiveKind::Number => {
                    let integer = *primitive == PrimitiveKind::Integer;
                    let mut checks = Vec::new();
                    let base = match (integer, coerce.numbers) {
                        (true, true) => {
                            checks.push(Check {
                                method: "int",
                                mini: "int",
                                argument: String::new(),
                            });
                            "z.coerce.number()"
                        }
                        (true, false) => "z.int()",
                        (false, true) => "z.coerce.number()",
                        (false, false) => "z.number()",
                    };
                    checks.extend(number_checks(constraints.number));
                    with_checks(base.into(), checks, &ctx)
                }
                PrimitiveKind::Boolean => "z.boolean()".into(),
                PrimitiveKind::Null => "z.null()".into(),
            };
            if *nullable {
                expr = nullable_expr(expr, &ctx);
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
                expr = nullable_expr(expr, &ctx);
            }
            expr
        }
        SchemaNode::Array {
            items,
            length,
            nullable,
            ..
        } => {
            let inner = schema_to_zod(items, ctx.alone())?;
            let mut expr = with_checks(format!("z.array({inner})"), length_checks(*length), &ctx);
            if *nullable {
                expr = nullable_expr(expr, &ctx);
            }
            expr
        }
        SchemaNode::Object { untyped: true, .. } => unknown_expr(ctx.mapping.unknown),
        SchemaNode::Object { .. } => object_to_zod(schema, ObjectStyle::Open, &[], ctx)?,
        SchemaNode::AllOf { items, nullable } => all_of_to_zod(items, *nullable, ctx)?,
        SchemaNode::OneOf { .. } | SchemaNode::AnyOf { .. } => union_to_zod(schema, ctx)?,
        SchemaNode::Unknown { .. } => unknown_expr(ctx.mapping.empty_schema),
    };
    Ok(base)
}

fn union_to_zod(schema: &SchemaNode, ctx: ZodCtx<'_>) -> Result<String> {
    let (SchemaNode::OneOf {
        items,
        nullable,
        discriminator,
    }
    | SchemaNode::AnyOf {
        items,
        nullable,
        discriminator,
    }) = schema
    else {
        return schema_to_zod(schema, ctx);
    };
    if items.is_empty() {
        return Ok("z.never()".into());
    }
    let (tags, kind) = union_kind(schema, &ctx);
    if items.len() > 1
        && let Some(discriminator) = discriminator
        && every_member_is_tagged(items, &tags, discriminator, &ctx)
        && let Some(tag) = shared_tag(items, &tags, discriminator, &ctx)
    {
        ctx.report(Finding::SharedTag {
            schema: ctx.component.to_string(),
            property: discriminator.property_name.clone(),
            tag,
        });
    }
    if kind == UnionKind::OpenStrictUnion && items.iter().any(|item| strictable(item, &ctx)) {
        ctx.report(Finding::OpenUnion(ctx.component.to_string()));
    }
    if matches!(kind, UnionKind::StrictUnion | UnionKind::OpenStrictUnion) {
        report_open_members(items, &ctx);
    }
    let spreads = match kind {
        UnionKind::StrictUnion if items.iter().any(|item| strictable(item, &ctx)) => {
            sibling_spreads(&ctx)?
        }
        _ => Vec::new(),
    };
    let parts = union_members(items, &tags, discriminator.as_ref(), kind, &spreads, ctx)?;
    let members = parts.join(", ");
    let expr = match kind {
        _ if parts.len() == 1 => members,
        UnionKind::Discriminated(property) => {
            format!("z.discriminatedUnion({}, [{members}])", quote(property))
        }
        UnionKind::Xor => format!("z.xor([{members}])"),
        UnionKind::StrictUnion | UnionKind::OpenStrictUnion | UnionKind::Union => {
            format!("z.union([{members}])")
        }
    };
    Ok(if *nullable {
        nullable_expr(expr, &ctx)
    } else {
        expr
    })
}

fn report_open_members(items: &[SchemaNode], ctx: &ZodCtx<'_>) {
    for (index, item) in items.iter().enumerate() {
        if let MemberPlan::Open(reason) = member_plan(item, ctx) {
            ctx.report(Finding::OpenMember {
                schema: ctx.owner.to_string(),
                member: match item {
                    SchemaNode::Ref { name } => name.clone(),
                    _ => format!("at index {index}"),
                },
                reason,
            });
        }
    }
}

fn all_of_to_zod(items: &[SchemaNode], nullable: bool, ctx: ZodCtx<'_>) -> Result<String> {
    if items.is_empty() {
        return Ok("z.unknown()".into());
    }
    let parts = match absorbing_part(items, &ctx) {
        Some(index) => vec![all_of_part(items, index, ctx)?],
        None => (0..items.len())
            .map(|index| all_of_part(items, index, ctx))
            .collect::<Result<Vec<_>>>()?,
    };
    let mut expr = parts[0].clone();
    for next in parts.iter().skip(1) {
        expr = format!("z.intersection({expr}, {next})");
    }
    if nullable {
        expr = nullable_expr(expr, &ctx);
    }
    Ok(expr)
}

fn all_of_part(items: &[SchemaNode], index: usize, ctx: ZodCtx<'_>) -> Result<String> {
    let siblings: Vec<&SchemaNode> = ctx
        .siblings
        .iter()
        .copied()
        .chain(
            items
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index)
                .map(|(_, other)| other),
        )
        .collect();
    schema_to_zod(
        &items[index],
        ZodCtx {
            siblings: &siblings,
            ..ctx
        },
    )
}

fn union_members(
    items: &[SchemaNode],
    tags: &[MemberTag],
    discriminator: Option<&Discriminator>,
    kind: UnionKind<'_>,
    spreads: &[Spread<'_>],
    ctx: ZodCtx<'_>,
) -> Result<Vec<String>> {
    items
        .iter()
        .zip(tags)
        .map(|(item, tag)| {
            if let Some((property, tag_enum)) = referenced_tag(item, tag, kind, &ctx) {
                return tag_inlined_member(item, property, tag_enum, ctx);
            }
            match (item, tag, discriminator) {
                (SchemaNode::Ref { name }, MemberTag::Narrow(values), Some(discriminator))
                    if object_arm(item, &ctx).is_some() =>
                {
                    Ok(tagged_member(
                        name,
                        item,
                        discriminator,
                        values,
                        kind,
                        spreads,
                        ctx,
                    ))
                }
                _ => match kind {
                    UnionKind::StrictUnion => strict_member(item, spreads, ctx),
                    _ => schema_to_zod(item, ctx),
                },
            }
        })
        .collect()
}

fn referenced_tag<'s>(
    item: &'s SchemaNode,
    tag: &MemberTag,
    kind: UnionKind<'s>,
    ctx: &ZodCtx<'s>,
) -> Option<(&'s str, &'s SchemaNode)> {
    let UnionKind::Discriminated(property) = kind else {
        return None;
    };
    if *tag != MemberTag::Free {
        return None;
    }
    let SchemaNode::Object { properties, .. } = object_arm(item, ctx)?.object else {
        return None;
    };
    let declared = properties.get(property)?;
    matches!(declared, SchemaNode::Ref { .. })
        .then(|| resolve(declared, ctx))
        .flatten()
        .map(|target| (property, target))
}

fn tag_inlined_member(
    item: &SchemaNode,
    property: &str,
    tag_enum: &SchemaNode,
    ctx: ZodCtx<'_>,
) -> Result<String> {
    match item {
        SchemaNode::Ref { name } => {
            let literal = schema_to_zod(tag_enum, ctx.alone())?;
            Ok(extended_ref(name, &tag_shape(property, &literal), ctx))
        }
        inline => {
            let mut inline = inline.clone();
            if let SchemaNode::Object { properties, .. } = &mut inline {
                properties.insert(property.to_string(), tag_enum.clone());
            }
            schema_to_zod(&inline, ctx)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ObjectStyle {
    Open,
    Strict,
}

fn object_to_zod(
    schema: &SchemaNode,
    style: ObjectStyle,
    spreads: &[Spread<'_>],
    ctx: ZodCtx<'_>,
) -> Result<String> {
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
    let ctx = ctx.alone();
    let mut fields: Vec<String> = spreads
        .iter()
        .map(|spread| format!("  ...{}", spread.shape))
        .collect();
    for (prop, prop_schema) in properties {
        let in_cycle = ctx.cycles.property_kind(ctx.component, prop_schema) != CycleKind::None;
        let field_ctx = ZodCtx {
            in_getter: ctx.in_getter || in_cycle,
            ..ctx
        };
        let mut field = schema_to_zod(prop_schema, field_ctx)?;
        let is_required = required.iter().any(|r| r == prop);
        if !is_required {
            field = optional_expr(field, &ctx);
        }
        let (mut checks, required_elsewhere) = shared_checks(spreads, prop);
        if !checks.is_empty() {
            checks.push(field);
            field = all_checks(checks, is_required || required_elsewhere, ctx);
        }
        let key = object_key(prop);
        if in_cycle {
            fields.push(format!("  get {key}() {{ return {field}; }}"));
        } else {
            fields.push(format!("  {key}: {field}"));
        }
    }
    let own: Vec<&str> = properties.keys().map(String::as_str).collect();
    fields.extend(
        colliding_fields(spreads, &own, ctx)
            .into_iter()
            .map(|field| format!("  {field}")),
    );
    let mut expr = object_call(style, &format!("\n{}\n", fields.join(",\n")));
    if let Some(ap) = additional_properties {
        let ap_expr = match ap.as_ref() {
            SchemaNode::Unknown { .. } => unknown_expr(ctx.mapping.unknown),
            other => schema_to_zod(other, ctx)?,
        };
        expr = catchall_expr(expr, ap_expr, &ctx);
    }
    if *nullable {
        expr = nullable_expr(expr, &ctx);
    }
    Ok(expr)
}

fn object_call(style: ObjectStyle, body: &str) -> String {
    let constructor = match style {
        ObjectStyle::Open => "z.object",
        ObjectStyle::Strict => "z.strictObject",
    };
    format!("{constructor}({{{body}}})")
}

#[derive(Clone)]
struct Spread<'s> {
    shape: String,
    fields: Vec<(&'s str, bool)>,
    nullable: bool,
}

impl<'s> Spread<'s> {
    fn of(shape: String, object: &'s SchemaNode) -> Self {
        let nullable = matches!(object, SchemaNode::Object { nullable: true, .. });
        let fields = match object {
            SchemaNode::Object {
                properties,
                required,
                ..
            } => properties
                .keys()
                .map(|key| (key.as_str(), required.contains(key)))
                .collect(),
            _ => Vec::new(),
        };
        Self {
            shape,
            fields,
            nullable,
        }
    }
}

fn component_shape(name: &str, object: &SchemaNode, ctx: ZodCtx<'_>) -> String {
    let schema = ctx.component_name(name);
    if matches!(object, SchemaNode::Object { nullable: true, .. }) {
        format!("{schema}.def.innerType.shape")
    } else {
        format!("{schema}.shape")
    }
}

fn with_nullable(object: &SchemaNode, keep: bool) -> std::borrow::Cow<'_, SchemaNode> {
    match object {
        SchemaNode::Object { nullable: true, .. } if !keep => {
            let mut object = object.clone();
            if let SchemaNode::Object { nullable, .. } = &mut object {
                *nullable = false;
            }
            std::borrow::Cow::Owned(object)
        }
        _ => std::borrow::Cow::Borrowed(object),
    }
}

fn shared_checks(spreads: &[Spread<'_>], key: &str) -> (Vec<String>, bool) {
    let mut checks = Vec::new();
    let mut required = false;
    for spread in spreads {
        if let Some((_, is_required)) = spread.fields.iter().find(|(field, _)| *field == key) {
            checks.push(format!("{}[{}]", spread.shape, quote(key)));
            required |= is_required;
        }
    }
    (checks, required)
}

fn all_checks(checks: Vec<String>, required: bool, ctx: ZodCtx<'_>) -> String {
    let expr = checks
        .into_iter()
        .reduce(|expr, next| format!("z.intersection({expr}, {next})"))
        .unwrap_or_default();
    if required {
        expr
    } else {
        optional_expr(expr, &ctx)
    }
}

fn colliding_fields(spreads: &[Spread<'_>], overridden: &[&str], ctx: ZodCtx<'_>) -> Vec<String> {
    let mut seen: HashSet<&str> = overridden.iter().copied().collect();
    let mut fields = Vec::new();
    for (key, _) in spreads.iter().flat_map(|spread| &spread.fields) {
        if !seen.insert(key) {
            continue;
        }
        let (checks, required) = shared_checks(spreads, key);
        if checks.len() > 1 {
            fields.push(format!(
                "{}: {}",
                object_key(key),
                all_checks(checks, required, ctx)
            ));
        }
    }
    fields
}

fn ref_expr(name: &str, method: &str, ctx: ZodCtx<'_>) -> String {
    let zod_name = ctx.component_name(name);
    lazy(format!("{zod_name}{method}"), ctx)
}

fn lazy(expression: String, ctx: ZodCtx<'_>) -> String {
    if ctx.in_getter || ctx.eager_refs {
        expression
    } else {
        format!("z.lazy(() => {expression})")
    }
}

struct Check {
    method: &'static str,
    mini: &'static str,
    argument: String,
}

fn with_checks(expr: String, checks: Vec<Check>, ctx: &ZodCtx<'_>) -> String {
    if checks.is_empty() {
        return expr;
    }
    if ctx.mini {
        let checks: Vec<String> = checks
            .iter()
            .map(|check| format!("z.{}({})", check.mini, check.argument))
            .collect();
        return format!("{expr}.check({})", checks.join(", "));
    }
    checks.iter().fold(expr, |expr, check| {
        format!("{expr}.{}({})", check.method, check.argument)
    })
}

fn nullable_expr(expr: String, ctx: &ZodCtx<'_>) -> String {
    if ctx.mini {
        format!("z.nullable({expr})")
    } else {
        format!("{expr}.nullable()")
    }
}

fn optional_expr(expr: String, ctx: &ZodCtx<'_>) -> String {
    if ctx.mini {
        format!("z.optional({expr})")
    } else {
        format!("{expr}.optional()")
    }
}

fn catchall_expr(expr: String, additional: String, ctx: &ZodCtx<'_>) -> String {
    if ctx.mini {
        format!("z.catchall({expr}, {additional})")
    } else {
        format!("{expr}.catchall({additional})")
    }
}

fn object_name<'s>(name: &'s str, ctx: &ZodCtx<'s>) -> &'s str {
    ctx.cycles
        .resolved_schema(name)
        .map_or(name, |(target, _)| target)
}

fn extended_ref(name: &str, shape: &str, ctx: ZodCtx<'_>) -> String {
    let name = object_name(name, &ctx);
    if ctx.mini {
        let base = ctx.component_name(name);
        lazy(format!("z.extend({base}, {shape})"), ctx)
    } else {
        ref_expr(name, &format!(".extend({shape})"), ctx)
    }
}

fn chained_strict_ref(name: &str, shape: Option<&str>, ctx: ZodCtx<'_>) -> Option<String> {
    let name = object_name(name, &ctx);
    let extend = shape
        .map(|shape| format!(".extend({shape})"))
        .unwrap_or_default();
    (!ctx.mini).then(|| ref_expr(name, &format!("{extend}.strict()"), ctx))
}

fn tag_shape(property: &str, literal: &str) -> String {
    format!("{{ {}: {literal} }}", object_key(property))
}

fn length_checks(length: LengthBounds) -> Vec<Check> {
    [
        ("min", "minLength", length.min),
        ("max", "maxLength", length.max),
    ]
    .into_iter()
    .filter_map(|(method, mini, bound)| {
        bound.map(|bound| Check {
            method,
            mini,
            argument: bound.to_string(),
        })
    })
    .collect()
}

const DATE_FROM_STRING: &str = "typeof value === 'string' ? new Date(value) : value";

const BIGINT_FROM_INTEGER: &str = "(typeof value === 'number' && Number.isInteger(value)) || (typeof value === 'string' && /^-?\\d+$/.test(value)) ? BigInt(value) : value";

fn preprocessed(convert: &str, schema: String) -> String {
    format!("z.pipe(z.transform((value) => {convert}), {schema})")
}

fn unknown_expr(kind: UnknownType) -> String {
    format!("z.{}()", kind.as_str())
}

fn bigint_checks(bounds: NumberBounds) -> Vec<Check> {
    let whole = |bound: f64| format!("{bound}n");
    [
        ("min", "gte", bounds.minimum.map(f64::ceil)),
        ("max", "lte", bounds.maximum.map(f64::floor)),
        ("gt", "gt", bounds.exclusive_minimum.map(f64::floor)),
        ("lt", "lt", bounds.exclusive_maximum.map(f64::ceil)),
        ("multipleOf", "multipleOf", bounds.multiple_of),
    ]
    .into_iter()
    .filter_map(|(method, mini, bound)| {
        bound.map(|bound| Check {
            method,
            mini,
            argument: whole(bound),
        })
    })
    .collect()
}

fn number_checks(bounds: NumberBounds) -> Vec<Check> {
    [
        ("min", "gte", bounds.minimum),
        ("max", "lte", bounds.maximum),
        ("gt", "gt", bounds.exclusive_minimum),
        ("lt", "lt", bounds.exclusive_maximum),
        ("multipleOf", "multipleOf", bounds.multiple_of),
    ]
    .into_iter()
    .filter_map(|(method, mini, bound)| {
        bound.map(|bound| Check {
            method,
            mini,
            argument: bound.to_string(),
        })
    })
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
    OpenStrictUnion,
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

fn union_kind<'s>(schema: &'s SchemaNode, ctx: &ZodCtx<'s>) -> (Vec<MemberTag>, UnionKind<'s>) {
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
        _ => return (Vec::new(), UnionKind::Union),
    };
    let tags = member_tags(items, discriminator.as_ref(), ctx);
    if let Some(discriminator) = discriminator
        && every_member_is_tagged(items, &tags, discriminator, ctx)
        && shared_tag(items, &tags, discriminator, ctx).is_none()
    {
        let property = discriminator.property_name.as_str();
        return (tags, UnionKind::Discriminated(property));
    }
    if !exclusive {
        return (tags, UnionKind::Union);
    }
    let kind = match ctx.zod.one_of_type {
        OneOfType::Xor => UnionKind::Xor,
        OneOfType::Union if siblings_merge(ctx) => UnionKind::StrictUnion,
        OneOfType::Union => UnionKind::OpenStrictUnion,
    };
    (tags, kind)
}

fn siblings_merge(ctx: &ZodCtx<'_>) -> bool {
    ctx.siblings.iter().all(|sibling| mergeable(sibling, ctx))
}

fn every_member_is_tagged<'s>(
    items: &'s [SchemaNode],
    tags: &[MemberTag],
    discriminator: &Discriminator,
    ctx: &ZodCtx<'s>,
) -> bool {
    items.iter().zip(tags).all(|(item, tag)| match tag {
        MemberTag::Free => object_arm(item, ctx)
            .is_some_and(|arm| arm.discriminates(&discriminator.property_name, ctx)),
        MemberTag::Narrow(_) => extendable(item, ctx),
        MemberTag::Conflict(_) => false,
    })
}

fn shared_tag<'s>(
    items: &'s [SchemaNode],
    tags: &[MemberTag],
    discriminator: &Discriminator,
    ctx: &ZodCtx<'s>,
) -> Option<String> {
    let mut claimed: HashSet<String> = HashSet::new();
    items.iter().zip(tags).find_map(|(item, tag)| {
        let values: HashSet<String> = match tag {
            MemberTag::Narrow(values) => values.iter().map(EnumValue::literal).collect(),
            _ => object_arm(item, ctx)
                .map(|arm| arm.accepted_tags(&discriminator.property_name, ctx))
                .unwrap_or_default(),
        };
        let mut shared: Vec<String> = values.intersection(&claimed).cloned().collect();
        shared.sort();
        claimed.extend(values);
        shared.into_iter().next()
    })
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
    spreads: &[Spread<'_>],
    ctx: ZodCtx<'_>,
) -> String {
    let literals: Vec<String> = values.iter().map(EnumValue::literal).collect();
    let literal = match literals.as_slice() {
        [one] => format!("z.literal({one})"),
        many => format!("z.literal([{}])", many.join(", ")),
    };
    let property = discriminator.property_name.as_str();
    let arm = object_arm(item, &ctx);
    let nullable = arm.as_ref().is_some_and(ObjectArm::nullable);
    if kind == UnionKind::StrictUnion
        && let Some(arm) = arm.filter(ObjectArm::closed)
    {
        let tag = Some((property, literal.as_str()));
        let strict = strict_ref(name, arm.object, spreads, tag, ctx);
        return if nullable && spreads.iter().all(|spread| spread.nullable) {
            nullable_expr(strict, &ctx)
        } else {
            strict
        };
    }
    let shape = tag_shape(property, &literal);
    if nullable {
        let object = format!(
            "{}.def.innerType",
            ctx.component_name(object_name(name, &ctx))
        );
        let extended = if ctx.mini {
            format!("z.extend({object}, {shape})")
        } else {
            format!("{object}.extend({shape})")
        };
        return nullable_expr(lazy(extended, ctx), &ctx);
    }
    extended_ref(name, &shape, ctx)
}

fn strict_ref(
    name: &str,
    object: &SchemaNode,
    spreads: &[Spread<'_>],
    tag: Option<(&str, &str)>,
    ctx: ZodCtx<'_>,
) -> String {
    let nullable = matches!(object, SchemaNode::Object { nullable: true, .. });
    let shape = tag.map(|(property, literal)| tag_shape(property, literal));
    if spreads.is_empty()
        && !nullable
        && let Some(strict) = chained_strict_ref(name, shape.as_deref(), ctx)
    {
        return strict;
    }
    let target = object_name(name, &ctx);
    let own = Spread::of(component_shape(target, object, ctx), object);
    strict_spreads(spreads, vec![own], tag, ctx)
}

fn strict_spreads(
    spreads: &[Spread<'_>],
    own: Vec<Spread<'_>>,
    tag: Option<(&str, &str)>,
    ctx: ZodCtx<'_>,
) -> String {
    let tagged = tag.map(|(property, literal)| {
        let (mut checks, _) = shared_checks(spreads, property);
        checks.push(literal.to_string());
        format!(
            "{}: {}",
            object_key(property),
            all_checks(checks, true, ctx)
        )
    });
    let all: Vec<Spread<'_>> = spreads.iter().cloned().chain(own).collect();
    let overridden: Vec<&str> = tag.iter().map(|(property, _)| *property).collect();
    let entries: Vec<String> = all
        .iter()
        .map(|spread| format!("...{}", spread.shape))
        .chain(colliding_fields(&all, &overridden, ctx))
        .chain(tagged)
        .collect();
    let body = format!(" {} ", entries.join(", "));
    lazy(object_call(ObjectStyle::Strict, &body), ctx)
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

    fn accepted_tags(&self, property: &str, ctx: &ZodCtx<'s>) -> HashSet<String> {
        let SchemaNode::Object { properties, .. } = self.object else {
            return HashSet::new();
        };
        let Some(SchemaNode::Enum {
            values, nullable, ..
        }) = properties
            .get(property)
            .and_then(|property| resolve(property, ctx))
        else {
            return HashSet::new();
        };
        values
            .iter()
            .map(EnumValue::literal)
            .chain(nullable.then(|| "null".to_string()))
            .collect()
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
        .filter(|object| matches!(object, SchemaNode::Object { untyped: false, .. }))
        .map(|object| ObjectArm { object, via_ref })
}

fn resolve<'s>(schema: &'s SchemaNode, ctx: &ZodCtx<'s>) -> Option<&'s SchemaNode> {
    match schema {
        SchemaNode::Ref { name } => ctx.cycles.resolved_schema(name).map(|(_, target)| target),
        other => Some(other),
    }
}

enum MemberPlan<'s> {
    Strict(ObjectArm<'s>),
    Merge,
    AsWritten,
    Open(OpenReason),
}

fn member_plan<'s>(item: &'s SchemaNode, ctx: &ZodCtx<'s>) -> MemberPlan<'s> {
    if let Some(arm) = object_arm(item, ctx) {
        return if arm.closed() {
            MemberPlan::Strict(arm)
        } else {
            MemberPlan::AsWritten
        };
    }
    if merge_of(item, ctx) == Merge::Leaves {
        return MemberPlan::Merge;
    }
    if absorbs(item, ctx) {
        return MemberPlan::AsWritten;
    }
    let recursive = matches!(item, SchemaNode::Ref { name } if ctx.cycles.is_circular(name));
    match resolve(item, ctx) {
        Some(SchemaNode::Object {
            additional_properties: None,
            ..
        }) => MemberPlan::Open(OpenReason::Recursive),
        Some(SchemaNode::AllOf { items, .. })
            if items.iter().all(|part| {
                !matches!(
                    resolve(part, ctx),
                    Some(SchemaNode::OneOf { .. } | SchemaNode::AnyOf { .. })
                )
            }) =>
        {
            MemberPlan::Open(if recursive {
                OpenReason::Recursive
            } else {
                OpenReason::Unspreadable
            })
        }
        _ => MemberPlan::AsWritten,
    }
}

fn strict_member<'s>(
    item: &'s SchemaNode,
    spreads: &[Spread<'_>],
    ctx: ZodCtx<'s>,
) -> Result<String> {
    let keeps_null = spreads.iter().all(|spread| spread.nullable);
    match member_plan(item, &ctx) {
        MemberPlan::Strict(ObjectArm { via_ref: None, .. }) => {
            let item = with_nullable(item, keeps_null);
            let object = object_to_zod(&item, ObjectStyle::Strict, spreads, ctx)?;
            Ok(if spreads.is_empty() {
                object
            } else {
                lazy(object, ctx)
            })
        }
        MemberPlan::Strict(
            arm @ ObjectArm {
                via_ref: Some(name),
                ..
            },
        ) => {
            let strict = strict_ref(name, arm.object, spreads, None, ctx);
            Ok(if arm.nullable() && keeps_null {
                nullable_expr(strict, &ctx)
            } else {
                strict
            })
        }
        MemberPlan::Merge => {
            let leaves = merge_leaves(item, &ctx).unwrap_or_default();
            let nullable = keeps_null && leaves.iter().all(Leaf::nullable);
            let own = leaf_spreads(leaves, &ctx)?;
            let strict = strict_spreads(spreads, own, None, ctx);
            Ok(if nullable {
                nullable_expr(strict, &ctx)
            } else {
                strict
            })
        }
        MemberPlan::AsWritten | MemberPlan::Open(_) => schema_to_zod(item, ctx),
    }
}

fn strictable<'s>(item: &'s SchemaNode, ctx: &ZodCtx<'s>) -> bool {
    match object_arm(item, ctx) {
        Some(arm) => arm.closed(),
        None => merge_of(item, ctx) == Merge::Leaves,
    }
}

fn needs_siblings<'s>(schema: &'s SchemaNode, ctx: &ZodCtx<'s>) -> bool {
    let mut seen = HashSet::new();
    let mut pending = vec![schema];
    while let Some(schema) = pending.pop() {
        match schema {
            SchemaNode::Ref { name } if seen.insert(name.as_str()) => {
                pending.extend(ctx.cycles.resolved_schema(name).map(|(_, target)| target));
            }
            SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
                let (_, kind) = union_kind(schema, ctx);
                if matches!(kind, UnionKind::StrictUnion | UnionKind::OpenStrictUnion)
                    && items.iter().any(|item| strictable(item, ctx))
                {
                    return true;
                }
                pending.extend(items);
            }
            SchemaNode::AllOf { items, .. } => pending.extend(items),
            _ => {}
        }
    }
    false
}

enum Leaf<'s> {
    Component(&'s str, &'s SchemaNode),
    Inline(&'s SchemaNode),
}

impl Leaf<'_> {
    fn nullable(&self) -> bool {
        let (Leaf::Component(_, object) | Leaf::Inline(object)) = self;
        matches!(object, SchemaNode::Object { nullable: true, .. })
    }
}

fn merge_leaves<'s>(part: &'s SchemaNode, ctx: &ZodCtx<'s>) -> Option<Vec<Leaf<'s>>> {
    match part {
        SchemaNode::Unknown { .. } | SchemaNode::Object { untyped: true, .. } => Some(Vec::new()),
        SchemaNode::AllOf {
            items,
            nullable: false,
        } => {
            let mut leaves = Vec::new();
            for item in items {
                leaves.extend(merge_leaves(item, ctx)?);
            }
            Some(leaves)
        }
        SchemaNode::Ref { name } if !ctx.cycles.is_circular(name) => {
            match ctx.cycles.resolved_schema(name)? {
                (_, schema @ SchemaNode::AllOf { .. }) => merge_leaves(schema, ctx),
                (target, schema) => object_arm(part, ctx)
                    .is_some_and(|arm| arm.closed())
                    .then(|| vec![Leaf::Component(target, schema)]),
            }
        }
        SchemaNode::Object {
            properties,
            additional_properties: None,
            ..
        } => properties
            .values()
            .all(|property| ctx.cycles.property_kind(ctx.component, property) == CycleKind::None)
            .then(|| vec![Leaf::Inline(part)]),
        _ => None,
    }
}

fn merge_of<'s>(part: &'s SchemaNode, ctx: &ZodCtx<'s>) -> Merge {
    ctx.resolved.step();
    match part {
        SchemaNode::AllOf {
            items,
            nullable: false,
        } => {
            let mut merge = Merge::Nothing;
            for item in items {
                match merge_of(item, ctx) {
                    Merge::Impossible => return Merge::Impossible,
                    Merge::Nothing => {}
                    Merge::Leaves => merge = Merge::Leaves,
                }
            }
            merge
        }
        SchemaNode::Ref { name } if !ctx.cycles.is_circular(name) => {
            match ctx.cycles.resolved_schema(name) {
                Some((target, schema @ SchemaNode::AllOf { .. })) => {
                    once(&ctx.resolved.merges, target.to_string(), || {
                        merge_of(schema, ctx)
                    })
                }
                _ => leaf_merge(part, ctx),
            }
        }
        _ => leaf_merge(part, ctx),
    }
}

fn leaf_merge<'s>(part: &'s SchemaNode, ctx: &ZodCtx<'s>) -> Merge {
    match merge_leaves(part, ctx) {
        None => Merge::Impossible,
        Some(leaves) if leaves.is_empty() => Merge::Nothing,
        Some(_) => Merge::Leaves,
    }
}

fn mergeable<'s>(part: &'s SchemaNode, ctx: &ZodCtx<'s>) -> bool {
    merge_of(part, ctx) != Merge::Impossible
}

fn sibling_spreads<'s>(ctx: &ZodCtx<'s>) -> Result<Vec<Spread<'s>>> {
    let leaves = ctx
        .siblings
        .iter()
        .filter_map(|sibling| merge_leaves(sibling, ctx))
        .flatten()
        .collect();
    leaf_spreads(leaves, ctx)
}

fn leaf_spreads<'s>(leaves: Vec<Leaf<'s>>, ctx: &ZodCtx<'s>) -> Result<Vec<Spread<'s>>> {
    leaves
        .into_iter()
        .map(|leaf| match leaf {
            Leaf::Component(name, object) => {
                Ok(Spread::of(component_shape(name, object, *ctx), object))
            }
            Leaf::Inline(object) => {
                let printed =
                    object_to_zod(&with_nullable(object, false), ObjectStyle::Open, &[], *ctx)?;
                Ok(Spread::of(format!("{printed}.shape"), object))
            }
        })
        .collect()
}

fn absorbs<'s>(schema: &'s SchemaNode, ctx: &ZodCtx<'s>) -> bool {
    ctx.resolved.step();
    match schema {
        SchemaNode::Ref { name } if !ctx.cycles.is_circular(name) => {
            let Some((name, target)) = ctx.cycles.resolved_schema(name) else {
                return false;
            };
            let key = (name.to_string(), siblings_merge(ctx));
            once(&ctx.resolved.absorbs, key, || absorbs(target, ctx))
        }
        SchemaNode::OneOf {
            items,
            nullable: false,
            ..
        }
        | SchemaNode::AnyOf {
            items,
            nullable: false,
            ..
        } => {
            union_kind(schema, ctx).1 == UnionKind::StrictUnion
                && items
                    .iter()
                    .all(|item| strictable(item, ctx) || absorbs(item, ctx))
        }
        SchemaNode::AllOf {
            items,
            nullable: false,
        } => absorbing_part(items, ctx).is_some(),
        _ => false,
    }
}

fn absorbing_part<'s>(items: &'s [SchemaNode], ctx: &ZodCtx<'s>) -> Option<usize> {
    let index = items.iter().position(|item| absorbs(item, ctx))?;
    items
        .iter()
        .enumerate()
        .all(|(other, item)| other == index || mergeable(item, ctx))
        .then_some(index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use specmint::plugin::naming_for;
    use specmint::testing::{config, spec};

    const TWICE: &str = r##"T$N: { allOf: [ { $ref: "#/components/schemas/T$B" }, { $ref: "#/components/schemas/T$B" } ] }"##;
    const DIAMOND: &str = r##"A$N: { allOf: [ { $ref: "#/components/schemas/T$B" }, { type: object, properties: { a: { type: string } } } ] }
    B$N: { allOf: [ { $ref: "#/components/schemas/T$B" }, { type: object, properties: { b: { type: string } } } ] }
    T$N: { allOf: [ { $ref: "#/components/schemas/A$N" }, { $ref: "#/components/schemas/B$N" } ] }"##;

    fn steps(shape: &str, depth: usize) -> usize {
        let mut source = String::from(
            "openapi: 3.0.3\ninfo: { title: t, version: \"1\" }\npaths: {}\ncomponents:\n  schemas:\n    T0: { type: object, properties: { id: { type: string } } }\n",
        );
        for at in 1..=depth {
            let schemas = shape
                .replace("$N", &at.to_string())
                .replace("$B", &(at - 1).to_string());
            let _ = writeln!(source, "    {schemas}");
        }
        let (spec, config) = (
            spec(&source),
            config(json!({ "plugins": { "ts": true, "zod": true } })),
        );
        let naming = naming_for([&ZodPlugin as &dyn Plugin], &config, &spec).unwrap();
        let resolved = Resolved::default();
        render_zod_once(
            &PluginContext {
                config: &config,
                naming: &naming,
                spec: &spec,
            },
            &ZodOptions::from_config(&config).unwrap(),
            &resolved,
        )
        .unwrap();
        resolved.steps.get()
    }

    #[test]
    fn schemas_reached_by_two_paths_are_worked_out_once() {
        for shape in [TWICE, DIAMOND] {
            let (half, whole) = (steps(shape, 50), steps(shape, 100));
            assert!(
                whole <= half * 5,
                "{shape} took {half} steps at depth 50 and {whole} at depth 100"
            );
        }
    }
}
