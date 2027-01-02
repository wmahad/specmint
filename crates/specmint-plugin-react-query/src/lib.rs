use std::fmt::Write as _;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;

use specmint::barrel::BarrelFolder;
use specmint::config::{Config, PluginOutput};
use specmint::error::Result;
use specmint::naming::Declaration;
use specmint::plugin::{OutputFile, Plugin, PluginContext};
use specmint::write::StarterFile;
use specmint_hooks::{
    CLIENT_CONFIG, CustomOptions, HookCore, HookFile, HookKind, HookOperation, HookOptionsTypes,
    HookReturnType, HookSettings, InfiniteSetting, KeyOptions, MethodGroupSetting, QueryVariant,
    SuspenseSetting, check_return_type,
};
use specmint_plugin_client::ClientOptions;
use specmint_plugin_ts::TsOptions;

pub struct ReactQueryPlugin;

const IMPORT_PATH: &str = "@tanstack/react-query";

const QUERY_IMPORTS: [&str; 17] = [
    "queryOptions",
    "infiniteQueryOptions",
    "useQuery",
    "useSuspenseQuery",
    "useInfiniteQuery",
    "useSuspenseInfiniteQuery",
    "QueryClient",
    "QueryKey",
    "InfiniteData",
    "UseQueryOptions",
    "UseQueryResult",
    "UseSuspenseQueryOptions",
    "UseSuspenseQueryResult",
    "UseInfiniteQueryOptions",
    "UseInfiniteQueryResult",
    "UseSuspenseInfiniteQueryOptions",
    "UseSuspenseInfiniteQueryResult",
];

const MUTATION_IMPORTS: [&str; 5] = [
    "mutationOptions",
    "useMutation",
    "QueryClient",
    "UseMutationOptions",
    "UseMutationResult",
];

const GLOBALS: [&str; 1] = ["Error"];

const LOCALS: [&str; 11] = [
    "options",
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
pub struct ReactQueryOptions {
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
    pub suspense: SuspenseSetting,
    #[serde(default)]
    pub infinite: InfiniteSetting,
    #[serde(default, deserialize_with = "specmint_hooks::not_null")]
    pub custom_options: Option<CustomOptions>,
    #[serde(default)]
    pub return_type: HookReturnType,
}

impl Default for ReactQueryOptions {
    fn default() -> Self {
        Self {
            output: default_output(),
            hooks: false,
            query: MethodGroupSetting::default(),
            mutation: MethodGroupSetting::default(),
            query_key: KeyOptions::default(),
            mutation_key: KeyOptions::default(),
            suspense: SuspenseSetting::default(),
            infinite: InfiniteSetting::default(),
            custom_options: None,
            return_type: HookReturnType::default(),
        }
    }
}

fn default_output() -> PluginOutput {
    PluginOutput::new("hooks")
}

impl ReactQueryOptions {
    pub fn from_config(config: &Config) -> Result<Self> {
        config.plugins.section_or_default(ReactQueryPlugin.name())
    }

    pub fn settings(&self) -> Result<HookSettings> {
        HookSettings::new(
            ReactQueryPlugin.name(),
            &self.output.path,
            &self.query,
            &self.mutation,
            IMPORT_PATH,
        )?
        .with_variants(&self.suspense, &self.infinite)?
        .with_keys(&self.query_key, &self.mutation_key)?
        .with_custom_options(self.custom_options.as_ref(), &reserved())
        .map(|settings| settings.with_return_type(self.return_type))
    }
}

fn reserved() -> Vec<&'static str> {
    QUERY_IMPORTS
        .iter()
        .chain(&MUTATION_IMPORTS)
        .chain(&LOCALS)
        .chain(&GLOBALS)
        .chain(&TYPE_PARAMETERS)
        .copied()
        .collect()
}

impl Plugin for ReactQueryPlugin {
    fn name(&self) -> &'static str {
        "reactQuery"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        &["ts", "client"]
    }

    fn options_schema(&self, generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        generator.subschema_for::<ReactQueryOptions>()
    }

    fn check_options(&self, config: &Config) -> Result<()> {
        let options = ReactQueryOptions::from_config(config)?;
        options.settings()?;
        check_return_type(
            self.name(),
            options.return_type,
            ClientOptions::from_config(config)?.return_type,
        )
    }

    fn output_files(&self, config: &Config) -> Result<Vec<PathBuf>> {
        ReactQueryOptions::from_config(config)?.settings()?;
        Ok(Vec::new())
    }

    fn starter_files(&self, config: &Config) -> Result<Vec<StarterFile>> {
        let options = ReactQueryOptions::from_config(config)?;
        Ok(options
            .settings()?
            .starter_files(&config.output, options.hooks))
    }

    fn barrel_folder(&self, config: &Config) -> Result<Option<BarrelFolder>> {
        let settings = ReactQueryOptions::from_config(config)?.settings()?;
        Ok(Some(BarrelFolder::new(settings.file(""))))
    }

    fn own_folder(&self, config: &Config) -> Result<Option<String>> {
        Ok(Some(ReactQueryOptions::from_config(config)?.output.path))
    }

    fn declared_names(&self, ctx: &PluginContext<'_>) -> Result<Vec<Declaration>> {
        let options = ReactQueryOptions::from_config(ctx.config)?;
        let namespace = TsOptions::from_config(ctx.config)?.type_namespace(|| Ok(Vec::new()))?;
        HookCore::new(ctx, options.settings()?, namespace)?.declarations(&reserved(), options.hooks)
    }

    fn warnings(&self, ctx: &PluginContext<'_>, _selected: &[&str]) -> Result<Vec<String>> {
        let options = ReactQueryOptions::from_config(ctx.config)?;
        Ok(HookCore::new(ctx, options.settings()?, None)?.warnings(options.hooks))
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = ReactQueryOptions::from_config(ctx.config)?;
        let namespace =
            TsOptions::from_config(ctx.config)?.type_namespace(|| self.declared_names(ctx))?;
        let core = HookCore::new(ctx, options.settings()?, namespace)?;
        core.files(
            &ctx.config.output,
            options.hooks,
            &HOOK_OPTIONS_TYPES,
            |operation, file| {
                Render {
                    operation,
                    file,
                    hooks: options.hooks,
                }
                .contents()
            },
        )
    }
}

struct Render<'r, 't, 'a> {
    operation: &'r HookOperation<'t, 'a>,
    file: &'r HookFile<'r>,
    hooks: bool,
}

const HOOK_OPTIONS_TYPES: HookOptionsTypes = HookOptionsTypes {
    query: QUERY_HOOK_OPTIONS,
    mutation: MUTATION_HOOK_OPTIONS,
};

const QUERY_HOOK_OPTIONS: &str = "type QueryHookOptions<THook> = THook extends (options: never, hookOptions?: { query?: infer TOptions }) => unknown
  ? Omit<NonNullable<TOptions>, 'client' | 'queryKey' | 'select'>
  : never;
";

const MUTATION_HOOK_OPTIONS: &str = "type MutationHookOptions<THook> = THook extends (hookOptions?: { mutation?: infer TOptions }) => unknown
  ? Omit<NonNullable<TOptions>, 'client' | 'mutationKey'>
  : never;
";

struct Hook {
    function: &'static str,
    options: &'static str,
    result: &'static str,
}

fn hook(variant: QueryVariant) -> Hook {
    match variant {
        QueryVariant::Query => Hook {
            function: "useQuery",
            options: "UseQueryOptions",
            result: "UseQueryResult",
        },
        QueryVariant::Suspense => Hook {
            function: "useSuspenseQuery",
            options: "UseSuspenseQueryOptions",
            result: "UseSuspenseQueryResult",
        },
        QueryVariant::Infinite => Hook {
            function: "useInfiniteQuery",
            options: "UseInfiniteQueryOptions",
            result: "UseInfiniteQueryResult",
        },
        QueryVariant::SuspenseInfinite => Hook {
            function: "useSuspenseInfiniteQuery",
            options: "UseSuspenseInfiniteQueryOptions",
            result: "UseSuspenseInfiniteQueryResult",
        },
    }
}

impl Render<'_, '_, '_> {
    fn imports(&self) -> (Vec<&'static str>, Vec<&'static str>) {
        let mut types = Vec::new();
        let mut values = Vec::new();
        match self.operation.kind {
            HookKind::Query => {
                let variants = self.operation.variants(self.hooks);
                if self.hooks {
                    types.extend(["QueryClient", "QueryKey"]);
                }
                if variants.iter().any(|variant| variant.infinite()) {
                    types.push("InfiniteData");
                }
                if variants.iter().any(|variant| !variant.infinite()) {
                    values.push("queryOptions");
                }
                if variants.iter().any(|variant| variant.infinite()) {
                    values.push("infiniteQueryOptions");
                }
                if self.hooks {
                    for variant in variants {
                        let hook = hook(variant);
                        types.extend([hook.options, hook.result]);
                        values.push(hook.function);
                    }
                }
            }
            HookKind::Mutation => {
                if self.hooks {
                    types.extend(["QueryClient", "UseMutationOptions", "UseMutationResult"]);
                }
                values.push("mutationOptions");
                if self.hooks {
                    values.push("useMutation");
                }
            }
        }
        (types, values)
    }

    fn contents(&self) -> String {
        let (types, values) = self.imports();
        let mut out = self.file.imports(
            self.operation,
            &types,
            &format!("{{ {} }}", values.join(", ")),
        );
        match self.operation.kind {
            HookKind::Query => {
                out.push_str(self.operation.key_helper());
                for (position, variant) in
                    self.operation.variants(self.hooks).into_iter().enumerate()
                {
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

    fn query(&self, out: &mut String, variant: QueryVariant) {
        let operation = self.operation;
        let names = operation.names.query(variant);
        let data = operation.data_type();
        let error = operation.error_type();
        let key = &names.key_type;
        let options = format!("Options<{}>", operation.options_type());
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
        let query_key = operation.query_key_call(variant, "options");
        let (key_parameter, factory_key, query_key) = if self.hooks {
            (
                format!(", TQueryKey extends QueryKey = {key}"),
                "TQueryKey",
                format!("{query_key} as QueryKey as TQueryKey"),
            )
        } else {
            (String::new(), key.as_str(), query_key)
        };
        let _ = write!(
            out,
            "\nexport function {}<TData = {default_data}{key_parameter}>({}) {{\n",
            names.options,
            operation.options_parameter("options", &options)
        );
        let _ = writeln!(
            out,
            "  return {factory}<{data}, {error}, TData, {factory_key}{page}>({{"
        );
        let _ = writeln!(out, "    queryKey: {query_key},");
        let _ = writeln!(out, "    queryFn: {},", operation.query_fn(variant));
        if let Some(paging) = operation.paging.as_ref().filter(|_| variant.infinite()) {
            for option in paging.options() {
                let _ = writeln!(out, "    {option},");
            }
        }
        out.push_str("  });\n}\n");
        if !self.hooks {
            return;
        }
        let hook = hook(variant);
        let options_type = format!("{}<{data}, {error}, TData, TQueryKey{page}>", hook.options);
        let _ = write!(
            out,
            "\nexport function {}<TData = {default_data}, TQueryKey extends QueryKey = {key}>(\n  {},\n  hookOptions: {{\n    query?: Partial<Omit<{options_type}, 'queryFn'>> & {{ client?: QueryClient }};\n    client?: {CLIENT_CONFIG};\n  }} = {{}},\n): {}<TData, {error}> & {{ queryKey: TQueryKey }} {{\n",
            names.hook,
            operation.options_parameter("options", &options),
            hook.result
        );
        out.push_str(
            "  const { query: { client: queryClient, ...queryConfig } = {}, client: config } = hookOptions;\n",
        );
        let _ = writeln!(
            out,
            "  const factory = {}<TData, TQueryKey>({{ ...config, ...options }});",
            names.options
        );
        let custom = self.file.custom_options(out, operation, &names.hook);
        out.push_str(
            "  const queryKey = (queryConfig.queryKey ?? factory.queryKey) as TQueryKey;\n",
        );
        let _ = writeln!(
            out,
            "  return Object.assign({}({{ ...factory, {custom}...queryConfig, queryKey }} as {options_type}, queryClient), {{ queryKey }});\n}}",
            hook.function
        );
    }

    fn mutation(&self, out: &mut String) {
        let operation = self.operation;
        let names = &operation.names.mutation;
        let data = operation.data_type();
        let error = operation.error_type();
        let variables = if operation.options_required {
            operation.options_type().to_string()
        } else {
            format!("{} | void", operation.options_type())
        };
        out.push_str(&operation.mutation_key_helper());
        let _ = write!(
            out,
            "\nexport function {}<TContext = unknown>(config: {CLIENT_CONFIG} = {{}}) {{\n",
            names.options
        );
        let _ = writeln!(
            out,
            "  return mutationOptions<{data}, {error}, {variables}, TContext>({{"
        );
        let _ = writeln!(out, "    mutationKey: {}(),", names.key);
        let _ = writeln!(out, "    mutationFn: {},", operation.mutation_fn());
        out.push_str("  });\n}\n");
        if !self.hooks {
            return;
        }
        let _ = write!(
            out,
            "\nexport function {}<TContext = unknown>(\n  hookOptions: {{\n    mutation?: Omit<UseMutationOptions<{data}, {error}, {variables}, TContext>, 'mutationFn'> & {{ client?: QueryClient }};\n    client?: {CLIENT_CONFIG};\n  }} = {{}},\n): UseMutationResult<{data}, {error}, {variables}, TContext> {{\n",
            names.hook
        );
        out.push_str(
            "  const { mutation: { client: queryClient, ...mutationConfig } = {}, client: config } = hookOptions;\n",
        );
        let custom = self.file.custom_options(out, operation, &names.hook);
        let cast = if self.file.has_custom_options() {
            format!(" as UseMutationOptions<{data}, {error}, {variables}, TContext>")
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
