mod faker_expr;
mod locale;
mod names;
mod pagination;

use std::fmt::Write as _;
use std::path::PathBuf;

use indexmap::IndexSet;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::faker_expr::{FakerCtx, TypePath, enum_literal_list, faker_expr};
pub use crate::locale::FakerLocale;
use crate::pagination::Pagination;
use specmint::adapter::{SchemaMap, SchemaNode};
use specmint::config::{
    AffixNamingPatch, AffixNamingRule, CaseStyle, Config, OutputConfig, OverrideKind, PluginOutput,
};
use specmint::cycles::Cycles;
use specmint::error::Result;
use specmint::naming::{
    AffixNames, AffixOverride, Declaration, Naming, Scope, Slot, apply_affix_rule_with_suffix,
    quote,
};
use specmint::plugin::{OutputFile, Plugin, PluginContext};
use specmint_plugin_ts::{
    EnumShape, OperationTypeNames, OperationTypes, SchemaTypeNames, TsOptions, TypeName,
    blob_schema_names, body_types_binary_as_blob, request_body_as_typed, shared_binary_types,
};

pub struct FakerPlugin;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FakerOptions {
    #[serde(default = "default_output")]
    pub output: PluginOutput,
    #[serde(default = "default_seed")]
    pub seed: u64,
    #[serde(default)]
    pub locale: FakerLocale,
    #[serde(default)]
    pub naming: AffixNamingPatch,
    #[serde(default)]
    pub overrides: Vec<AffixOverride>,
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

fn default_seed() -> u64 {
    2
}

impl Default for FakerOptions {
    fn default() -> Self {
        Self {
            output: default_output(),
            seed: default_seed(),
            locale: FakerLocale::default(),
            naming: AffixNamingPatch::default(),
            overrides: Vec::new(),
        }
    }
}

impl FakerOptions {
    pub fn from_config(config: &Config) -> Result<Self> {
        config.plugins.section_or_default(FakerPlugin.name())
    }

    pub fn import_path(&self, output: &OutputConfig) -> String {
        specmint::write::relative_import(output, &self.output.path)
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
        let scope = Scope::File(options.output.path.clone());
        let reserved = PRELUDE_NAMES
            .iter()
            .map(|name| (name.to_string(), Slot::Reserved));
        let imports = type_imports(&ctx.spec.schemas, &schema_types, &operation_types);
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
        let strip_readonly = TsOptions::from_config(ctx.config)?.strip_readonly;
        let blobs = blob_schema_names(ctx.spec);
        Ok(ctx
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
            .collect())
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = FakerOptions::from_config(ctx.config)?;
        let body = render_factories(ctx, &options)?;
        Ok(vec![OutputFile {
            relative_path: PathBuf::from(options.output.path),
            contents: body,
        }])
    }
}

fn render_factories(ctx: &PluginContext<'_>, cfg: &FakerOptions) -> Result<String> {
    let spec = ctx.spec;
    let naming = ctx.naming;
    let types = TsOptions::from_config(ctx.config)?;
    let types_file = types.import_path(&ctx.config.output);
    let type_styles = types.styles()?;
    let schema_types = SchemaTypeNames::new(naming, &type_styles, &spec.schemas);
    let schemas: &SchemaMap = &spec.schemas;
    let cycles = Cycles::new(schemas);
    let factory_names = cfg.names()?;
    let write_ctx = FactoryWriteCtx {
        naming,
        schemas,
        cycles: &cycles,
        factory_names: &factory_names,
        schema_types: &schema_types,
    };

    let operation_types = OperationTypes::new(naming, spec);
    let type_names: IndexSet<String> = type_imports(schemas, &schema_types, &operation_types)
        .into_iter()
        .map(|(name, _)| name)
        .collect();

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
        for (_, declared, schema) in names.status_names() {
            let factory = factory_names.operation(declared);
            let type_name = &declared.name;
            let schema = schema.without_write_only();
            write_schema_factory(&mut out, &factory, type_name, None, &schema, &write_ctx)?;
            out.push('\n');
        }
        if let Some(alias) = names.success_alias_name()
            && let Some((_, status_type, _)) = names
                .status_names()
                .find(|(code, _, _)| Some(*code) == names.success_status())
        {
            let type_name = &alias.name;
            let factory = factory_names.operation(alias);
            let status_factory = factory_names.operation(status_type);
            let _ = writeln!(
                out,
                "export function {factory}(\n  overrides?: DeepPartial<{type_name}>,\n): {type_name} {{"
            );
            let _ = writeln!(out, "  return {status_factory}(overrides);");
            let _ = writeln!(out, "}}");
            out.push('\n');
        }
        if let (Some(declared), Some(request_body)) = (names.body_name(), &operation.request_body) {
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
    if !type_names.is_empty() {
        let _ = writeln!(header, "import type {{");
        for name in &type_names {
            let _ = writeln!(header, "  {name},");
        }
        let _ = writeln!(header, "}} from {};", quote(&types_file));
    }
    let _ = writeln!(header, "faker.seed({});", cfg.seed);
    header.push('\n');
    header.push_str(&prelude(&out));
    header.push('\n');
    header.push_str(&out);
    Ok(header)
}

const PRELUDE_NAMES: [&str; 18] = [
    "Array",
    "Blob",
    "Extract",
    "Math",
    "NonNullable",
    "Number",
    "Object",
    "ReadonlyArray",
    "Record",
    "faker",
    "DeepPartial",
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
    for names in operation_types.iter() {
        imports.extend(
            names
                .status_names()
                .map(|(_, type_name, _)| type_name)
                .chain(names.success_alias_name())
                .chain(sent_body_name(names))
                .map(|type_name| (type_name.name.clone(), type_name.slot.clone())),
        );
    }
    imports
}

#[derive(Clone, Copy)]
struct FactoryWriteCtx<'a> {
    naming: &'a Naming,
    schemas: &'a SchemaMap,
    cycles: &'a Cycles<'a>,
    factory_names: &'a FactoryNames,
    schema_types: &'a SchemaTypeNames<'a>,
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
            let is_enum = matches!(schemas.get(name), Some(SchemaNode::Enum { .. }));
            if is_enum {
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
                let _ = writeln!(
                    out,
                    "export function {factory}(\n  overrides?: DeepPartial<{type_name}>,\n): {type_name} {{"
                );
                let _ = writeln!(out, "  return {target_factory}(overrides);");
                let _ = writeln!(out, "}}");
            }
        }
        SchemaNode::Array { items, .. } => {
            let _ = writeln!(
                out,
                "export function {factory}(\n  overrides?: DeepPartial<{type_name}>,\n): {type_name} {{"
            );
            let item_path = TypePath::new(type_name).item();
            let faker_ctx = FakerCtx::for_schema(
                root_schema_name,
                ctx.cycles,
                ctx.factory_names,
                ctx.schema_types,
            )
            .with_type(Some(&item_path));
            let item_expr = match items.as_ref() {
                SchemaNode::Ref { name } => {
                    let item_factory = ctx.factory_names.schema(naming, name);
                    format!("{item_factory}()")
                }
                other => faker_expr(other, naming, schemas, faker_ctx),
            };
            let _ = writeln!(
                out,
                "  const defaults: {type_name} = arrayOf(() => ({item_expr}));"
            );
            let _ = writeln!(
                out,
                "  return overrides === undefined ? defaults : (overrides as {type_name});"
            );
            let _ = writeln!(out, "}}");
        }
        _ => {
            let type_path = TypePath::new(type_name);
            let faker_ctx = FakerCtx::for_schema(
                root_schema_name,
                ctx.cycles,
                ctx.factory_names,
                ctx.schema_types,
            )
            .with_type(Some(&type_path));
            let defaults = faker_expr(schema, naming, schemas, faker_ctx);
            let pagination = Pagination::detect(schema, schemas);
            let _ = writeln!(
                out,
                "export function {factory}(\n  overrides?: DeepPartial<{type_name}>,\n): {type_name} {{"
            );
            let _ = writeln!(out, "  const defaults: {type_name} = {defaults};");
            if let Some(pagination) = pagination {
                let paths = pagination.literal();
                let _ = writeln!(
                    out,
                    "  return overrides === undefined ? withSyncedPagination(defaults, {paths}) : withSyncedPagination(applyOverrides<{type_name}>(defaults, overrides), {paths}, overrides);"
                );
            } else {
                let _ = writeln!(
                    out,
                    "  return overrides === undefined ? defaults : applyOverrides<{type_name}>(defaults, overrides);"
                );
            }
            let _ = writeln!(out, "}}");
        }
    }
    Ok(())
}

fn uses(body: &str, name: &str) -> bool {
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    body.match_indices(name).any(|(at, _)| {
        !body[..at].chars().next_back().is_some_and(is_ident)
            && !body[at + name.len()..].chars().next().is_some_and(is_ident)
    })
}

fn prelude(body: &str) -> String {
    let pagination = uses(body, "withSyncedPagination");
    let mut prelude = String::new();
    if pagination || uses(body, "DeepPartial") {
        prelude.push_str(DEEP_PARTIAL);
    }
    if uses(body, "arrayOf") {
        prelude.push_str(ARRAY_OF);
    }
    if uses(body, "applyOverrides") {
        prelude.push_str(APPLY_OVERRIDES);
    }
    if pagination {
        prelude.push_str(PAGINATION);
    }
    prelude.push_str(CONFIGURE_FAKER);
    prelude
}

const DEEP_PARTIAL: &str = r#"type DeepPartial<T> = T extends Array<infer U>
  ? Array<DeepPartial<U>>
  : T extends object
    ? { [K in keyof T]?: DeepPartial<T[K]> }
    : T;

"#;

const ARRAY_OF: &str = r#"function arrayOf<T>(item: () => T, count: { min: number; max: number } = { min: 1, max: 3 }): T[] {
  return faker.helpers.multiple(item, { count });
}

"#;

const APPLY_OVERRIDES: &str = r#"function applyOverrides<T>(base: T, overrides: DeepPartial<T>): T {
  if (overrides === null || overrides === undefined) return base;
  if (Array.isArray(overrides)) return overrides as T;
  if (typeof overrides !== 'object') return overrides as T;
  if (typeof base !== 'object' || base === null || Array.isArray(base)) return overrides as T;
  return { ...(base as Record<string, unknown>), ...(overrides as Record<string, unknown>) } as T;
}

"#;

const PAGINATION: &str = r#"type PaginationPaths = {
  list: string[];
  count: string[][];
  page: string[][];
  pages: string[][];
  pageSize: string[][];
  offset: string[][];
};

function readPath(value: unknown, path: string[]): unknown {
  let current = value;
  for (const key of path) {
    if (typeof current !== 'object' || current === null) return undefined;
    current = (current as Record<string, unknown>)[key];
  }
  return current;
}

function writePath(value: unknown, path: string[], next: unknown): unknown {
  if (path.length === 0) return next;
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return value;
  const record = value as Record<string, unknown>;
  const [key, ...rest] = path;
  if (key === undefined || !(key in record)) return value;
  return { ...record, [key]: writePath(record[key], rest, next) };
}

function withSyncedPagination<T>(value: T, paths: PaginationPaths, overrides?: DeepPartial<T>): T {
  const list = readPath(value, paths.list);
  if (!Array.isArray(list)) return value;
  let result: unknown = value;
  const sync = (fieldPaths: string[][], fieldValue: number) => {
    for (const path of fieldPaths) {
      if (readPath(overrides, path) === undefined) result = writePath(result, path, fieldValue);
    }
  };
  const firstNumber = (fieldPaths: string[][]) =>
    fieldPaths
      .map((path) => readPath(result, path))
      .find((field): field is number => typeof field === 'number' && field > 0);
  sync(paths.count, list.length);
  sync(paths.page, 1);
  sync(paths.offset, 0);
  const count = firstNumber(paths.count) ?? list.length;
  const pageSize = firstNumber(paths.pageSize);
  sync(paths.pages, pageSize === undefined ? 1 : Math.max(1, Math.ceil(count / pageSize)));
  return result as T;
}

"#;

const CONFIGURE_FAKER: &str = r#"export function configureFaker(opts: { seed?: number }): void {
  if (opts.seed !== undefined) faker.seed(opts.seed);
}
"#;
