use std::fmt::Write as _;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;

use specmint::adapter::SchemaNode;
use specmint::banner;
use specmint::barrel::BarrelFolder;
use specmint::config::{Config, PluginOutput};
use specmint::cycles::Cycles;
use specmint::error::{Error, Result};
use specmint::naming::{Declaration, quote};
use specmint::plugin::{OutputFile, Plugin, PluginContext};
use specmint::write::{StarterFile, import_between};
use specmint_hooks::{
    CLIENT_CONFIG, CustomOptions, HookCore, HookFile, HookKind, HookOperation, HookReturnType,
    HookSettings, InfiniteSetting, KeyOptions, MethodGroupSetting, QueryVariant, SuspenseSetting,
    TANSTACK_HOOK_OPTIONS, check_return_type,
};
use specmint_plugin_client::{ClientOptions, RUNTIME_DIR, runtime_file};
use specmint_plugin_ts::TsOptions;

pub struct VueQueryPlugin;

const IMPORT_PATH: &str = "@tanstack/vue-query";

const HELPERS_FILE: &str = "vueQuery.ts";

const NO_CHECK: &str = "// @ts-nocheck";

const HELPERS: &str = include_str!("../templates/vueQuery.ts");

const LIBRARY_IMPORTS: [&str; 16] = [
    "queryOptions",
    "infiniteQueryOptions",
    "useQuery",
    "useInfiniteQuery",
    "useMutation",
    "QueryClient",
    "QueryKey",
    "InfiniteData",
    "UseQueryOptions",
    "UseQueryReturnType",
    "UseInfiniteQueryOptions",
    "UseInfiniteQueryReturnType",
    "MutationObserverOptions",
    "UseMutationOptions",
    "UseMutationReturnType",
    "Error",
];

const VUE_IMPORTS: [&str; 4] = ["computed", "toValue", "ComputedRef", "MaybeRefOrGetter"];

const HELPER_IMPORTS: [&str; 4] = [
    "MaybeReactive",
    "WithoutRefs",
    "reactiveOption",
    "resolveOptions",
];

const LOCALS: [&str; 13] = [
    "options",
    "request",
    "current",
    "pageParam",
    "hookOptions",
    "signal",
    "variables",
    "config",
    "queryClient",
    "queryConfig",
    "mutationConfig",
    "factory",
    "queryKey",
];

const TYPE_PARAMETERS: [&str; 3] = ["TData", "TQueryKey", "TContext"];

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct VueQueryOptions {
    #[serde(default = "default_output")]
    pub output: PluginOutput,
    #[serde(default)]
    pub hooks: bool,
    #[serde(default)]
    pub query: MethodGroupSetting,
    #[serde(default)]
    pub mutation: MethodGroupSetting,
    #[serde(default)]
    pub query_key: KeyOptions,
    #[serde(default)]
    pub mutation_key: KeyOptions,
    #[serde(default)]
    pub infinite: InfiniteSetting,
    #[serde(default, deserialize_with = "specmint_hooks::not_null")]
    pub custom_options: Option<CustomOptions>,
    #[serde(default)]
    pub return_type: HookReturnType,
}

impl Default for VueQueryOptions {
    fn default() -> Self {
        Self {
            output: default_output(),
            hooks: false,
            query: MethodGroupSetting::default(),
            mutation: MethodGroupSetting::default(),
            query_key: KeyOptions::default(),
            mutation_key: KeyOptions::default(),
            infinite: InfiniteSetting::default(),
            custom_options: None,
            return_type: HookReturnType::default(),
        }
    }
}

fn default_output() -> PluginOutput {
    PluginOutput::new("hooks")
}

impl VueQueryOptions {
    pub fn from_config(config: &Config) -> Result<Self> {
        let name = VueQueryPlugin.name();
        let given = config
            .plugins
            .section::<serde_json::Map<String, serde_json::Value>>(name)?;
        if given.is_some_and(|options| options.contains_key("suspense")) {
            return Err(Error::config(format!(
                "plugins.{name}.suspense: Vue Query has no suspense hooks; remove it, and await the `suspense()` function that every query hook returns instead"
            )));
        }
        config.plugins.section_or_default(name)
    }

    pub fn settings(&self) -> Result<HookSettings> {
        HookSettings::new(
            VueQueryPlugin.name(),
            &self.output.path,
            &self.query,
            &self.mutation,
            IMPORT_PATH,
        )?
        .with_variants(&SuspenseSetting::default(), &self.infinite)?
        .with_keys(&self.query_key, &self.mutation_key)?
        .with_custom_options(self.custom_options.as_ref(), &reserved())
        .map(|settings| settings.with_return_type(self.return_type))
    }
}

fn reserved() -> Vec<&'static str> {
    LIBRARY_IMPORTS
        .iter()
        .chain(&VUE_IMPORTS)
        .chain(&HELPER_IMPORTS)
        .chain(&LOCALS)
        .chain(&TYPE_PARAMETERS)
        .copied()
        .collect()
}

impl Plugin for VueQueryPlugin {
    fn name(&self) -> &'static str {
        "vueQuery"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        &["ts", "client"]
    }

    fn options_schema(&self, generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        generator.subschema_for::<VueQueryOptions>()
    }

    fn check_options(&self, config: &Config) -> Result<()> {
        let options = VueQueryOptions::from_config(config)?;
        options.settings()?;
        check_return_type(
            self.name(),
            options.return_type,
            ClientOptions::from_config(config)?.return_type,
        )
    }

    fn output_files(&self, config: &Config) -> Result<Vec<PathBuf>> {
        VueQueryOptions::from_config(config)?.settings()?;
        Ok(vec![PathBuf::from(runtime_file(HELPERS_FILE))])
    }

    fn starter_files(&self, config: &Config) -> Result<Vec<StarterFile>> {
        let options = VueQueryOptions::from_config(config)?;
        Ok(options
            .settings()?
            .starter_files(&config.output, options.hooks))
    }

    fn barrel_folder(&self, config: &Config) -> Result<Option<BarrelFolder>> {
        let settings = VueQueryOptions::from_config(config)?.settings()?;
        Ok(Some(BarrelFolder {
            internal: vec![RUNTIME_DIR.to_string()],
            ..BarrelFolder::new(settings.file(""))
        }))
    }

    fn declared_names(&self, ctx: &PluginContext<'_>) -> Result<Vec<Declaration>> {
        let options = VueQueryOptions::from_config(ctx.config)?;
        let namespace = TsOptions::from_config(ctx.config)?.type_namespace(|| Ok(Vec::new()))?;
        HookCore::new(ctx, options.settings()?, namespace)?.declarations(&reserved(), options.hooks)
    }

    fn warnings(&self, ctx: &PluginContext<'_>, _selected: &[&str]) -> Result<Vec<String>> {
        let options = VueQueryOptions::from_config(ctx.config)?;
        let core = HookCore::new(ctx, options.settings()?, None)?;
        let mut warnings = core.warnings(options.hooks);
        warnings.extend(self.endless_types(ctx, &core)?);
        Ok(warnings)
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = VueQueryOptions::from_config(ctx.config)?;
        let namespace =
            TsOptions::from_config(ctx.config)?.type_namespace(|| self.declared_names(ctx))?;
        let core = HookCore::new(ctx, options.settings()?, namespace)?;
        let output = &ctx.config.output;
        let helpers = runtime_file(HELPERS_FILE);
        let mut files = core.files(
            output,
            options.hooks,
            &TANSTACK_HOOK_OPTIONS,
            |operation, file| {
                let path = core.settings.file(&format!("{}.ts", operation.names.file));
                Render {
                    operation,
                    file,
                    hooks: options.hooks,
                    helpers: import_between(output, &path, &helpers),
                }
                .contents()
            },
        )?;
        files.push(OutputFile {
            relative_path: PathBuf::from(helpers),
            contents: HELPERS.to_string(),
        });
        Ok(files)
    }
}

impl VueQueryPlugin {
    fn endless_types(&self, ctx: &PluginContext<'_>, core: &HookCore<'_>) -> Result<Vec<String>> {
        let name = self.name();
        let banner = banner::for_plugin(ctx.config, &ctx.spec.meta, name)?.banner;
        if banner.is_some_and(|banner| banner.contains(NO_CHECK)) {
            return Ok(Vec::new());
        }
        let schemas = &ctx.spec.schemas;
        let cycles = Cycles::new(schemas);
        let endless = |schema: &SchemaNode| matches!(schema, SchemaNode::Ref { name } if cycles.is_circular_without_objects(name));
        Ok(core
            .operations()?
            .iter()
            .filter(|operation| {
                operation.kind == HookKind::Query
                    && (operation
                        .response_schemas()
                        .any(|schema| schema.reaches(schemas, &endless))
                        || operation
                            .body_schemas()
                            .any(|schema| is_endless(schema, &cycles)))
            })
            .map(|operation| {
                format!(
                    "{} takes or returns a type that contains itself through an array or a union, which Vue Query's types cannot hold, so type-checking the {name} files reports TS5115 or TS2589; set plugins.{name}.output.banner to `{NO_CHECK}`",
                    operation.operation().operation_id
                )
            })
            .collect())
    }
}

fn is_endless(schema: &SchemaNode, cycles: &Cycles<'_>) -> bool {
    match schema {
        SchemaNode::Ref { name } => {
            cycles.is_circular_without_objects(name)
                || cycles
                    .resolved_schema(name)
                    .is_some_and(|(_, schema)| is_endless(schema, cycles))
        }
        SchemaNode::Object { .. } => false,
        other => other
            .children()
            .into_iter()
            .any(|child| is_endless(child, cycles)),
    }
}

struct Render<'r, 't, 'a> {
    operation: &'r HookOperation<'t, 'a>,
    file: &'r HookFile<'r>,
    hooks: bool,
    helpers: String,
}

impl Render<'_, '_, '_> {
    fn contents(&self) -> String {
        let operation = self.operation;
        let (types, values) = self.library_imports();
        let values = if values.is_empty() {
            String::new()
        } else {
            format!("{{ {} }}", values.join(", "))
        };
        let mut out = self.vue_imports();
        out.push_str(&self.file.imports(operation, &types, &values));
        match operation.kind {
            HookKind::Query => {
                out.push_str(operation.key_helper());
                for (position, variant) in operation.variants(self.hooks).into_iter().enumerate() {
                    if position > 0 {
                        out.push('\n');
                    }
                    self.query(&mut out, variant);
                }
            }
            HookKind::Mutation => self.mutation(&mut out),
        }
        out
    }

    fn vue_imports(&self) -> String {
        let helpers = quote(&self.helpers);
        match (self.operation.kind, self.hooks) {
            (HookKind::Query, true) => format!(
                "import type {{ ComputedRef, MaybeRefOrGetter }} from 'vue';\nimport {{ computed, toValue }} from 'vue';\nimport type {{ MaybeReactive, WithoutRefs }} from {helpers};\nimport {{ reactiveOption, resolveOptions }} from {helpers};\n"
            ),
            (HookKind::Query, false) => format!(
                "import {{ computed }} from 'vue';\nimport type {{ MaybeReactive }} from {helpers};\nimport {{ reactiveOption, resolveOptions }} from {helpers};\n"
            ),
            (HookKind::Mutation, true) => {
                format!("import type {{ WithoutRefs }} from {helpers};\n")
            }
            (HookKind::Mutation, false) => String::new(),
        }
    }

    fn library_imports(&self) -> (Vec<&'static str>, Vec<&'static str>) {
        let operation = self.operation;
        if operation.kind == HookKind::Mutation {
            let mut types = vec!["MutationObserverOptions"];
            let mut values = Vec::new();
            if self.hooks {
                types.extend(["QueryClient", "UseMutationOptions", "UseMutationReturnType"]);
                values.push("useMutation");
            }
            return (types, values);
        }
        let infinite = operation.paging.is_some();
        let mut types = Vec::new();
        let mut values = vec!["queryOptions"];
        if self.hooks {
            types.extend([
                "QueryClient",
                "QueryKey",
                "UseQueryOptions",
                "UseQueryReturnType",
            ]);
            values.push("useQuery");
        }
        if infinite {
            types.push("InfiniteData");
            values.push("infiniteQueryOptions");
            if self.hooks {
                types.extend(["UseInfiniteQueryOptions", "UseInfiniteQueryReturnType"]);
                values.push("useInfiniteQuery");
            }
        }
        (types, values)
    }

    fn query(&self, out: &mut String, variant: QueryVariant) {
        let operation = self.operation;
        let names = operation.names.query(variant);
        let data = operation.data_type();
        let error = operation.error_type();
        let key = &names.key_type;
        let options = format!("Options<{}>", operation.options_type());
        let parameter =
            operation.options_parameter("options", &format!("MaybeReactive<{options}>"));
        let page_param = operation.page_param_type().filter(|_| variant.infinite());
        let (factory, default_data, page) = match page_param {
            Some(page_param) => (
                "infiniteQueryOptions",
                format!("InfiniteData<{data}, {page_param}>"),
                format!(", {page_param}"),
            ),
            None => ("queryOptions", data.clone(), String::new()),
        };
        out.push_str(&operation.query_key_helper(variant));
        let query_key = operation.query_key_call(variant, "request.value");
        let query_key = if operation.key_reads_options() {
            format!("reactiveOption(() => {query_key})")
        } else {
            query_key
        };
        let _ = write!(
            out,
            "\nexport function {}<TData = {default_data}>({parameter}) {{\n  const request = computed(() => resolveOptions<{options}>(options));\n",
            names.options
        );
        let _ = writeln!(
            out,
            "  return {factory}<{data}, {error}, TData, {key}{page}>({{"
        );
        let _ = writeln!(out, "    queryKey: {query_key},");
        let _ = writeln!(
            out,
            "    queryFn: reactiveOption(() => {{\n      const current = request.value;\n      return {};\n    }}),",
            operation.query_fn(variant, "current")
        );
        if let Some(paging) = operation.paging.as_ref().filter(|_| variant.infinite()) {
            for option in paging.options() {
                let _ = writeln!(out, "    {option},");
            }
        }
        out.push_str("  });\n}\n");
        if !self.hooks {
            return;
        }
        let (function, options_type, result) = if variant.infinite() {
            (
                "useInfiniteQuery",
                format!("UseInfiniteQueryOptions<{data}, {error}, TData, TQueryKey{page}>"),
                "UseInfiniteQueryReturnType",
            )
        } else {
            (
                "useQuery",
                format!("UseQueryOptions<{data}, {error}, TData, {data}, TQueryKey>"),
                "UseQueryReturnType",
            )
        };
        let _ = write!(
            out,
            "\nexport function {}<TData = {default_data}, TQueryKey extends QueryKey = {key}>(\n  {parameter},\n  hookOptions: {{\n    query?: Partial<Omit<WithoutRefs<{options_type}>, 'queryKey' | 'queryFn'>> & {{ queryKey?: MaybeRefOrGetter<TQueryKey>; client?: QueryClient }};\n    client?: {CLIENT_CONFIG};\n  }} = {{}},\n): {result}<TData, {error}> & {{ queryKey: ComputedRef<TQueryKey> }} {{\n",
            names.hook
        );
        out.push_str(
            "  const { query: { client: queryClient, ...queryConfig } = {}, client: config } = hookOptions;\n",
        );
        let _ = writeln!(
            out,
            "  const factory = {}<TData>(() => ({{ ...config, ...toValue(options) }}));",
            names.options
        );
        let custom = self.file.custom_options(out, operation, &names.hook);
        out.push_str(
            "  const queryKey = computed(() => (toValue(queryConfig.queryKey) ?? toValue(factory.queryKey)) as TQueryKey);\n",
        );
        let _ = writeln!(
            out,
            "  return Object.assign({function}({{ ...factory, {custom}...queryConfig, queryKey }} as {options_type}, queryClient), {{ queryKey }});\n}}"
        );
    }

    fn mutation(&self, out: &mut String) {
        let operation = self.operation;
        let names = &operation.names.mutation;
        let types = format!(
            "{}, {}, {}, TContext",
            operation.data_type(),
            operation.error_type(),
            operation.variables_type()
        );
        out.push_str(&operation.mutation_key_helper());
        let _ = write!(
            out,
            "\nexport function {}<TContext = unknown>(config: {CLIENT_CONFIG} = {{}}): MutationObserverOptions<{types}> & {{ mutationKey: ReturnType<typeof {}> }} {{\n  return {{\n    mutationKey: {}(),\n    mutationFn: {},\n  }};\n}}\n",
            names.options,
            names.key,
            names.key,
            operation.mutation_fn()
        );
        if !self.hooks {
            return;
        }
        let _ = write!(
            out,
            "\nexport function {}<TContext = unknown>(\n  hookOptions: {{\n    mutation?: Omit<WithoutRefs<UseMutationOptions<{types}>>, 'mutationFn'> & {{ client?: QueryClient }};\n    client?: {CLIENT_CONFIG};\n  }} = {{}},\n): UseMutationReturnType<{types}> {{\n",
            names.hook
        );
        out.push_str(
            "  const { mutation: { client: queryClient, ...mutationConfig } = {}, client: config } = hookOptions;\n",
        );
        let custom = self.file.custom_options(out, operation, &names.hook);
        let cast = if self.file.has_custom_options() {
            format!(" as UseMutationOptions<{types}>")
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "  return useMutation({{ ...{}<TContext>(config), {custom}...mutationConfig, mutationKey: mutationConfig.mutationKey ?? {}() }}{cast}, queryClient);\n}}",
            names.options, names.key
        );
    }
}
