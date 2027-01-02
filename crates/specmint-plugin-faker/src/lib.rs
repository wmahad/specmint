mod all_of;
mod faker_expr;
mod helpers;
mod locale;
mod names;
mod pagination;
mod patterns;
mod syntax;

use std::fmt::Write as _;
use std::path::PathBuf;

use indexmap::IndexSet;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::all_of::{Combined, may_be_never};
use crate::faker_expr::{FakerCtx, TypePath, ValueOptions, enum_literal_list, faker_expr};
use crate::helpers::{Helper, Helpers};
pub use crate::locale::FakerLocale;
use crate::pagination::Pagination;
use specmint::adapter::{SchemaMap, SchemaNode};
use specmint::config::{
    AffixNamingPatch, AffixNamingRule, CaseStyle, Config, OutputConfig, OverrideKind, PluginOutput,
};
use specmint::cycles::{CycleKind, Cycles, resolve_ref_name};
use specmint::error::Result;
use specmint::naming::{
    AffixNames, AffixOverride, Declaration, Naming, Scope, Slot, apply_affix_rule_with_suffix,
    quote,
};
use specmint::plugin::{OutputFile, Plugin, PluginContext};
use specmint::write::check_file_path;
use specmint_plugin_ts::{
    EnumShape, OperationTypeNames, OperationTypes, SchemaTypeNames, TsOptions, TypeName,
    blob_schema_names, body_types_binary_as_blob, request_body_as_typed, shared_binary_types,
    text_scalar_schema,
};

pub struct FakerPlugin;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FakerOptions {
    #[serde(default = "default_output")]
    pub output: PluginOutput,
    #[serde(default)]
    pub seed: FakerSeed,
    #[serde(default)]
    pub locale: FakerLocale,
    #[serde(default)]
    pub type_mode: TypeMode,
    #[serde(default)]
    pub date_parser: DateParser,
    #[serde(default)]
    pub regex_generator: RegexGenerator,
    #[serde(default)]
    pub naming: AffixNamingPatch,
    #[serde(default)]
    pub overrides: Vec<AffixOverride>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum FakerSeed {
    One(u64),
    Many(Vec<u64>),
}

impl Default for FakerSeed {
    fn default() -> Self {
        Self::One(2)
    }
}

impl FakerSeed {
    fn literal(&self) -> String {
        match self {
            Self::One(seed) => seed.to_string(),
            Self::Many(seeds) => format!(
                "[{}]",
                seeds
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum TypeMode {
    #[default]
    Inferred,
    Schema,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum DateParser {
    #[default]
    Faker,
    Dayjs,
    Moment,
}

impl DateParser {
    pub fn library(self) -> Option<&'static str> {
        match self {
            Self::Faker => None,
            Self::Dayjs => Some("dayjs"),
            Self::Moment => Some("moment"),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum RegexGenerator {
    #[default]
    Faker,
    Randexp,
}

#[derive(Debug)]
pub struct FactoryNames(AffixNames);

impl FactoryNames {
    pub fn name(&self, type_name: &str) -> String {
        self.declared(type_name, "")
    }

    pub fn operation(&self, type_name: &TypeName) -> String {
        self.declared(&type_name.base, &type_name.dedupe)
    }

    pub fn schema(&self, naming: &Naming, schema_name: &str) -> String {
        self.declared(
            &naming.schema_value_base(schema_name),
            &naming.schema_dedupe_suffix(schema_name),
        )
    }

    fn declared(&self, base: &str, dedupe: &str) -> String {
        apply_affix_rule_with_suffix(base, dedupe, &self.0.rule_for(&format!("{base}{dedupe}")))
    }
}

fn default_naming() -> AffixNamingRule {
    AffixNamingRule {
        case: CaseStyle::PascalCase,
        prefix: "create".into(),
        suffix: String::new(),
    }
}

fn default_output() -> PluginOutput {
    PluginOutput::new("factories.ts")
}

impl Default for FakerOptions {
    fn default() -> Self {
        Self {
            output: default_output(),
            seed: FakerSeed::default(),
            locale: FakerLocale::default(),
            type_mode: TypeMode::default(),
            date_parser: DateParser::default(),
            regex_generator: RegexGenerator::default(),
            naming: AffixNamingPatch::default(),
            overrides: Vec::new(),
        }
    }
}

impl FakerOptions {
    pub fn from_config(config: &Config) -> Result<Self> {
        let options: Self = config.plugins.section_or_default(FakerPlugin.name())?;
        check_file_path(FakerPlugin.name(), &options.output.path)?;
        Ok(options)
    }

    fn value_options(&self) -> ValueOptions {
        ValueOptions {
            type_mode: self.type_mode,
            date_parser: self.date_parser,
            regex_generator: self.regex_generator,
        }
    }

    pub fn import_path(&self, output: &OutputConfig, from_file: &str) -> String {
        specmint::write::import_between(output, from_file, &self.output.path)
    }

    pub fn names(&self) -> Result<FactoryNames> {
        Ok(FactoryNames(AffixNames::new(
            default_naming().apply_patch(&self.naming),
            OverrideKind::SchemaName,
            self.overrides.clone(),
            "plugins.faker.overrides",
        )?))
    }
}

impl Plugin for FakerPlugin {
    fn name(&self) -> &'static str {
        "faker"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        &["ts"]
    }

    fn options_schema(&self, generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        generator.subschema_for::<FakerOptions>()
    }

    fn check_options(&self, config: &Config) -> Result<()> {
        FakerOptions::from_config(config).map(|_| ())
    }

    fn writes_test_data(&self) -> bool {
        true
    }

    fn declared_names(&self, ctx: &PluginContext<'_>) -> Result<Vec<Declaration>> {
        let options = FakerOptions::from_config(ctx.config)?;
        let factory_names = options.names()?;
        let types = TsOptions::from_config(ctx.config)?;
        let styles = types.styles()?;
        let schema_types = SchemaTypeNames::new(ctx.naming, &styles, &ctx.spec.schemas);
        let operation_types = OperationTypes::new(ctx.naming, ctx.spec);
        let is_namespaced = types.type_namespace(|| Ok(Vec::new()))?.is_some();
        let scope = Scope::File(options.output.path.clone());
        let reserved = PRELUDE_NAMES
            .iter()
            .map(|name| (name.to_string(), Slot::Reserved));
        let imports = type_imports(&ctx.spec.schemas, &schema_types, &operation_types)
            .into_iter()
            .filter(|(_, slot)| !(is_namespaced && matches!(slot, Slot::Schema(_))));
        let schema_factories = ctx.spec.schemas.keys().map(|name| {
            (
                factory_names.schema(ctx.naming, name),
                Slot::Schema(name.clone()),
            )
        });
        let operation_factories = operation_types.iter().flat_map(|names| {
            names
                .status_names()
                .map(|(_, type_name, _)| type_name)
                .chain(names.success_alias_name())
                .chain(sent_body_name(names))
                .filter(|type_name| type_name.reused_component().is_none())
                .map(|type_name| (factory_names.operation(type_name), type_name.slot.clone()))
        });
        Ok(reserved
            .chain(imports)
            .chain(schema_factories)
            .chain(operation_factories)
            .map(|(name, slot)| Declaration::new(scope.clone(), name, slot))
            .collect())
    }

    fn output_files(&self, config: &Config) -> Result<Vec<PathBuf>> {
        Ok(vec![PathBuf::from(
            FakerOptions::from_config(config)?.output.path,
        )])
    }

    fn warnings(&self, ctx: &PluginContext<'_>, _selected: &[&str]) -> Result<Vec<String>> {
        let options = FakerOptions::from_config(ctx.config)?;
        let strip_readonly = TsOptions::from_config(ctx.config)?.strip_readonly;
        let blobs = blob_schema_names(ctx.spec);
        let binary = ctx
            .spec
            .operations
            .iter()
            .flat_map(|operation| {
                shared_binary_types(operation, &ctx.spec.schemas, &blobs, strip_readonly)
                    .into_iter()
                    .map(|name| {
                        format!(
                            "the request body of {} refers to {name}, which JSON also uses, so its factory fills the binary properties with strings",
                            operation.operation_id
                        )
                    })
            })
            .collect::<Vec<_>>();
        Ok(binary
            .into_iter()
            .chain(patterns::pattern_warnings(
                ctx.spec,
                options.regex_generator,
            ))
            .chain(all_of::conflict_warnings(ctx.spec))
            .collect())
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = FakerOptions::from_config(ctx.config)?;
        let namespace =
            TsOptions::from_config(ctx.config)?.type_namespace(|| self.declared_names(ctx))?;
        let body = render_factories(ctx, &options, namespace)?;
        Ok(vec![OutputFile {
            relative_path: PathBuf::from(options.output.path),
            contents: body,
        }])
    }
}

fn render_factories(
    ctx: &PluginContext<'_>,
    cfg: &FakerOptions,
    namespace: Option<String>,
) -> Result<String> {
    let spec = ctx.spec;
    let naming = ctx.naming;
    let types = TsOptions::from_config(ctx.config)?;
    let types_file = types.import_path(&ctx.config.output, &cfg.output.path);
    let type_styles = types.styles()?;
    let operation_types = OperationTypes::new(naming, spec).in_namespace(namespace);
    let schema_types = SchemaTypeNames::new(naming, &type_styles, &spec.schemas)
        .in_namespace(operation_types.namespace());
    let schemas: &SchemaMap = &spec.schemas;
    let cycles = Cycles::new(schemas);
    let factory_names = cfg.names()?;
    let helpers = Helpers::default();
    let write_ctx = FactoryWriteCtx {
        helpers: &helpers,
        values: cfg.value_options(),
        naming,
        schemas,
        cycles: &cycles,
        factory_names: &factory_names,
        schema_types: &schema_types,
    };

    let local = types.local_operation_types(
        naming,
        spec,
        &operation_types,
        operation_type_names(&operation_types).map(|type_name| type_name.name.as_str()),
    )?;
    let used = type_imports(schemas, &schema_types, &operation_types);
    let used = || {
        used.iter()
            .map(|(name, slot)| (name.as_str(), slot.clone()))
    };
    let type_names: IndexSet<String> = local.imports(used()).map(|(name, _)| name).collect();

    let mut out = String::new();

    let blobs = blob_schema_names(spec);
    let blob_types = schema_types.with_binary_as_blob();
    let blob_ctx = FactoryWriteCtx {
        schema_types: &blob_types,
        ..write_ctx
    };
    for (schema_name, schema) in schemas {
        let schema_ctx = if blobs.contains(schema_name) {
            &blob_ctx
        } else {
            &write_ctx
        };
        let factory = factory_names.schema(naming, schema_name);
        let type_name = schema_types.reference_type_name(schema_name);
        write_schema_factory(
            &mut out,
            &factory,
            &type_name,
            Some(schema_name.as_str()),
            schema,
            schema_ctx,
        )?;
        out.push('\n');
    }

    for names in operation_types.iter() {
        let operation = names.operation();
        for (code, declared, schema) in names
            .status_names()
            .filter(|(_, declared, _)| declared.reused_component().is_none())
        {
            let status_ctx = if names.is_blob_status(code) {
                &blob_ctx
            } else {
                &write_ctx
            };
            let factory = factory_names.operation(declared);
            let type_name = &names.status_value_name(code).unwrap_or(declared).name;
            if let Some(scalar) = text_scalar_schema(operation, code, schemas) {
                write_stringified_factory(&mut out, &factory, type_name, scalar, status_ctx);
            } else {
                let schema = schema.without_write_only();
                write_schema_factory(&mut out, &factory, type_name, None, &schema, status_ctx)?;
            }
            out.push('\n');
        }
        if let Some(alias) = names.success_alias_name()
            && let Some((_, status_type, _)) = names
                .status_names()
                .find(|(code, _, _)| Some(*code) == names.success_status())
        {
            let type_name = &names.success_value_name().unwrap_or(alias).name;
            let factory = factory_names.operation(alias);
            let status_factory = factory_names.operation(status_type);
            let target = schema_of_status(names, status_type);
            let param = factory_param(&target, schemas, cfg.type_mode);
            write_forwarding_factory(&mut out, &factory, type_name, &status_factory, param);
            out.push('\n');
        }
        let own_body = names
            .body_name()
            .filter(|declared| declared.reused_component().is_none());
        if let (Some(declared), Some(request_body)) = (own_body, &operation.request_body) {
            let type_name = &declared.name;
            let factory = factory_names.operation(declared);
            let body_ctx = if body_types_binary_as_blob(operation) {
                &blob_ctx
            } else {
                &write_ctx
            };
            let typed = types.strip_readonly.then(|| {
                let binary = body_types_binary_as_blob(operation).then_some(&blobs);
                request_body_as_typed(request_body, schemas, binary)
            });
            let schema = typed.as_ref().unwrap_or(request_body);
            write_schema_factory(&mut out, &factory, type_name, None, schema, body_ctx)?;
            out.push('\n');
        }
    }

    let mut header = String::new();
    let _ = writeln!(
        header,
        "import {{ {} as faker }} from '@faker-js/faker';",
        cfg.locale.import_name()
    );
    if let Some(library) = cfg.date_parser.library()
        && helpers.uses_date_library()
    {
        let _ = writeln!(header, "import {library} from '{library}';");
        if cfg.date_parser == DateParser::Dayjs {
            let _ = writeln!(header, "import utc from 'dayjs/plugin/utc.js';");
            let _ = writeln!(header, "dayjs.extend(utc);");
        }
    }
    if helpers.uses(Helper::FromPattern) {
        let _ = writeln!(header, "import RandExp from 'randexp';");
    }
    if !type_names.is_empty() {
        let _ = writeln!(header, "import type {{");
        for name in &type_names {
            let _ = writeln!(header, "  {name},");
        }
        let _ = writeln!(header, "}} from {};", quote(&types_file));
    }
    if let Some(namespace) = local.namespace(used()) {
        let _ = writeln!(
            header,
            "import type * as {namespace} from {};",
            quote(&types_file)
        );
    }
    let _ = writeln!(header, "faker.seed({});", cfg.seed.literal());
    header.push('\n');
    header.push_str(&helpers.prelude());
    header.push('\n');
    header.push_str(&local.source);
    header.push_str(&out);
    Ok(header)
}

const PRELUDE_NAMES: [&str; 28] = [
    "Array",
    "Blob",
    "Extract",
    "Math",
    "NoInfer",
    "NonNullable",
    "Number",
    "Object",
    "Omit",
    "Partial",
    "ReadonlyArray",
    "Record",
    "RegExp",
    "ReturnType",
    "String",
    "faker",
    "dayjs",
    "moment",
    "utc",
    "RandExp",
    "fromPattern",
    "arrayOf",
    "applyOverrides",
    "PaginationPaths",
    "readPath",
    "writePath",
    "withSyncedPagination",
    "configureFaker",
];

fn sent_body_name<'n>(names: &'n OperationTypeNames<'_>) -> Option<&'n TypeName> {
    names
        .body_name()
        .filter(|_| names.operation().request_body.is_some())
}

fn type_imports(
    schemas: &SchemaMap,
    schema_types: &SchemaTypeNames<'_>,
    operation_types: &OperationTypes<'_>,
) -> Vec<(String, Slot)> {
    let mut imports: Vec<(String, Slot)> = schemas
        .keys()
        .map(|name| {
            (
                schema_types.reference_type_name(name),
                Slot::Schema(name.clone()),
            )
        })
        .collect();
    imports.extend(
        operation_type_names(operation_types)
            .filter(|type_name| type_name.reused_component().is_none())
            .map(|type_name| (type_name.name.clone(), type_name.slot.clone())),
    );
    imports
}

fn operation_type_names<'t>(
    operation_types: &'t OperationTypes<'_>,
) -> impl Iterator<Item = &'t TypeName> {
    operation_types.iter().flat_map(|names| {
        let alias = names.success_alias_name().filter(|_| {
            names
                .success_status()
                .is_some_and(|code| names.status_variants(code).next().is_none())
        });
        names
            .status_names()
            .filter_map(|(code, _, _)| names.status_value_name(code))
            .chain(alias)
            .chain(sent_body_name(names))
    })
}

#[derive(Clone, Copy)]
struct FactoryWriteCtx<'a> {
    naming: &'a Naming,
    schemas: &'a SchemaMap,
    cycles: &'a Cycles<'a>,
    factory_names: &'a FactoryNames,
    schema_types: &'a SchemaTypeNames<'a>,
    helpers: &'a Helpers,
    values: ValueOptions,
}

impl<'a> FactoryWriteCtx<'a> {
    fn faker_ctx(&self, root_schema: Option<&'a str>) -> FakerCtx<'a> {
        FakerCtx::for_schema(
            root_schema,
            self.cycles,
            self.factory_names,
            self.schema_types,
            self.helpers,
            self.values,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FactoryParam {
    Generic,
    Partial,
    Whole,
    Value,
}

pub(crate) fn factory_param(
    schema: &SchemaNode,
    schemas: &SchemaMap,
    mode: TypeMode,
) -> FactoryParam {
    match schema {
        SchemaNode::Enum { .. } => FactoryParam::Value,
        SchemaNode::Ref { name } => match schemas.get(resolve_ref_name(name, schemas)) {
            Some(SchemaNode::Ref { .. }) | None => FactoryParam::Partial,
            Some(target) => factory_param(target, schemas, mode),
        },
        SchemaNode::AllOf { items, nullable }
            if Combined::of(items, *nullable, schemas)
                .is_some_and(|combined| !combined.has_objects()) =>
        {
            FactoryParam::Whole
        }
        SchemaNode::Array { .. } | SchemaNode::Primitive { .. } | SchemaNode::Unknown { .. } => {
            FactoryParam::Whole
        }
        SchemaNode::Object {
            properties,
            additional_properties: None,
            nullable: false,
            ..
        } if mode == TypeMode::Inferred && !properties.is_empty() => FactoryParam::Generic,
        _ => FactoryParam::Partial,
    }
}

fn schema_of_status(names: &OperationTypeNames<'_>, status: &TypeName) -> SchemaNode {
    names
        .status_names()
        .find(|(_, type_name, _)| type_name.name == status.name)
        .map(|(_, _, schema)| schema.without_write_only())
        .unwrap_or(SchemaNode::Unknown { description: None })
}

fn write_forwarding_factory(
    out: &mut String,
    factory: &str,
    type_name: &str,
    target: &str,
    param: FactoryParam,
) {
    match param {
        FactoryParam::Generic => {
            let _ = writeln!(
                out,
                "export function {factory}<TData extends Partial<{type_name}> = object>(\n  data?: TData,\n) {{"
            );
        }
        FactoryParam::Partial => {
            let _ = writeln!(
                out,
                "export function {factory}(\n  data?: Partial<{type_name}>,\n): {type_name} {{"
            );
        }
        FactoryParam::Whole => {
            let _ = writeln!(
                out,
                "export function {factory}(data?: {type_name}): {type_name} {{"
            );
        }
        FactoryParam::Value => {
            let _ = writeln!(
                out,
                "export function {factory}(value?: {type_name}): {type_name} {{"
            );
            let _ = writeln!(out, "  return {target}(value);");
            let _ = writeln!(out, "}}");
            return;
        }
    }
    let _ = writeln!(out, "  return {target}(data);");
    let _ = writeln!(out, "}}");
}

fn write_stringified_factory(
    out: &mut String,
    factory: &str,
    type_name: &str,
    scalar: &SchemaNode,
    ctx: &FactoryWriteCtx<'_>,
) {
    let value = faker_expr(scalar, ctx.naming, ctx.schemas, ctx.faker_ctx(None));
    let _ = writeln!(
        out,
        "export function {factory}(data?: {type_name}): {type_name} {{"
    );
    let _ = writeln!(out, "  const defaults: {type_name} = String({value});");
    let _ = writeln!(out, "  return data === undefined ? defaults : data;");
    let _ = writeln!(out, "}}");
}

fn write_schema_factory(
    out: &mut String,
    factory: &str,
    type_name: &str,
    root_schema_name: Option<&str>,
    schema: &SchemaNode,
    ctx: &FactoryWriteCtx<'_>,
) -> Result<()> {
    let naming = ctx.naming;
    let schemas = ctx.schemas;
    match schema {
        SchemaNode::Enum { values, .. } => {
            let literals = enum_literal_list(values);
            let cast = match root_schema_name {
                Some(name) if ctx.schema_types.enum_shape(name) == Some(EnumShape::TsEnum) => {
                    format!(" as {type_name}[]")
                }
                _ => String::new(),
            };
            let _ = writeln!(
                out,
                "export function {factory}(value?: {type_name}): {type_name} {{"
            );
            if literals.is_empty() {
                let _ = writeln!(out, "  return value as {type_name};");
            } else {
                let _ = writeln!(
                    out,
                    "  return value ?? faker.helpers.arrayElement<{type_name}>([{literals}]{cast});"
                );
            }
            let _ = writeln!(out, "}}");
        }
        SchemaNode::Ref { name } => {
            let target_factory = ctx.factory_names.schema(naming, name);
            if matches!(schemas.get(name), Some(SchemaNode::Enum { .. })) {
                let _ = writeln!(
                    out,
                    "export function {factory}(value?: {type_name}): {type_name} {{"
                );
                if ctx.schema_types.reference_adds_null(name) {
                    let _ = writeln!(
                        out,
                        "  return value === undefined ? {target_factory}() : value;"
                    );
                } else {
                    let _ = writeln!(out, "  return {target_factory}(value);");
                }
                let _ = writeln!(out, "}}");
            } else {
                let param = factory_param(schema, schemas, ctx.values.type_mode);
                write_forwarding_factory(out, factory, type_name, &target_factory, param);
            }
        }
        SchemaNode::Array { items, .. } => {
            let _ = writeln!(
                out,
                "export function {factory}(data?: {type_name}): {type_name} {{"
            );
            let item_path = TypePath::new(type_name).item();
            let faker_ctx = ctx.faker_ctx(root_schema_name).with_type(Some(&item_path));
            let item_expr = match items.as_ref() {
                SchemaNode::Ref { name } => {
                    let item_factory = ctx.factory_names.schema(naming, name);
                    format!("{item_factory}()")
                }
                other => faker_expr(other, naming, schemas, faker_ctx),
            };
            let leads_back = match items.as_ref() {
                SchemaNode::Ref { name } => {
                    ctx.cycles.is_circular_without_objects(name)
                        && root_schema_name.is_some_and(|root| {
                            ctx.cycles.property_kind(root, items) != CycleKind::None
                        })
                }
                _ => false,
            };
            let defaults = if leads_back {
                "[]".to_string()
            } else {
                let array_of = ctx.helpers.name(Helper::ArrayOf);
                format!("{array_of}(() => ({item_expr}))")
            };
            let _ = writeln!(out, "  const defaults: {type_name} = {defaults};");
            let _ = writeln!(out, "  return data === undefined ? defaults : data;");
            let _ = writeln!(out, "}}");
        }
        _ => {
            let type_path = TypePath::new(type_name);
            let faker_ctx = ctx.faker_ctx(root_schema_name).with_type(Some(&type_path));
            let defaults = faker_expr(schema, naming, schemas, faker_ctx);
            let pagination = Pagination::detect(schema, schemas).map(|pagination| {
                (
                    ctx.helpers.name(Helper::SyncedPagination),
                    pagination.literal(),
                )
            });
            let param = factory_param(schema, schemas, ctx.values.type_mode);
            if param == FactoryParam::Generic {
                let circular = root_schema_name.is_some_and(|name| ctx.cycles.is_circular(name));
                let base = if circular {
                    type_name
                } else {
                    "typeof defaults"
                };
                let result = format!("Omit<{base}, keyof NoInfer<TData>> & NoInfer<TData>");
                let annotation = if circular {
                    format!(": {result}")
                } else {
                    String::new()
                };
                let _ = writeln!(
                    out,
                    "export function {factory}<TData extends Partial<{type_name}> = object>(\n  data?: TData,\n){annotation} {{"
                );
                if circular {
                    let _ = writeln!(out, "  const defaults: {type_name} = {defaults};");
                } else {
                    let _ = writeln!(out, "  const defaults = {defaults} satisfies {type_name};");
                }
                let through = match schema {
                    SchemaNode::Object { properties, .. }
                        if properties.values().any(|property| {
                            may_be_never(property, schemas, ctx.schema_types.mapping())
                        }) =>
                    {
                        "unknown as "
                    }
                    _ => "",
                };
                let merged = format!(
                    "(data === undefined ? defaults : {{ ...defaults, ...data }}) as {through}{result}"
                );
                match pagination {
                    Some((synced, paths)) => {
                        let _ = writeln!(out, "  return {synced}({merged}, {paths}, data);");
                    }
                    None => {
                        let _ = writeln!(out, "  return {merged};");
                    }
                }
            } else if param == FactoryParam::Whole {
                let _ = writeln!(
                    out,
                    "export function {factory}(data?: {type_name}): {type_name} {{"
                );
                let _ = writeln!(out, "  const defaults: {type_name} = {defaults};");
                let _ = writeln!(out, "  return data === undefined ? defaults : data;");
            } else {
                let _ = writeln!(
                    out,
                    "export function {factory}(\n  data?: Partial<{type_name}>,\n): {type_name} {{"
                );
                let _ = writeln!(out, "  const defaults: {type_name} = {defaults};");
                let apply = ctx.helpers.name(Helper::ApplyOverrides);
                let applied = format!("{apply}<{type_name}>(defaults, data)");
                match pagination {
                    Some((synced, paths)) => {
                        let _ = writeln!(
                            out,
                            "  return data === undefined ? {synced}(defaults, {paths}) : {synced}({applied}, {paths}, data);"
                        );
                    }
                    None => {
                        let _ =
                            writeln!(out, "  return data === undefined ? defaults : {applied};");
                    }
                }
            }
            let _ = writeln!(out, "}}");
        }
    }
    Ok(())
}
