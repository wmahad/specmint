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
    HookReturnType, HookSettings, KeyOptions, MethodGroupSetting, QueryVariant, check_return_type,
};
use specmint_plugin_client::ClientOptions;
use specmint_plugin_ts::TsOptions;

pub struct SwrPlugin;

const QUERY_IMPORT_PATH: &str = "swr";

const MUTATION_IMPORT_PATH: &str = "swr/mutation";

const LIBRARY_IMPORTS: [&str; 6] = [
    "useSWR",
    "SWRConfiguration",
    "SWRResponse",
    "useSWRMutation",
    "SWRMutationConfiguration",
    "SWRMutationResponse",
];

const GLOBALS: [&str; 3] = ["Error", "Object", "Promise"];

const LOCALS: [&str; 9] = [
    "options",
    "hookOptions",
    "queryConfig",
    "mutationConfig",
    "config",
    "shouldFetch",
    "immutable",
    "_key",
    "arg",
];

const TYPE_PARAMETERS: [&str; 1] = ["TThrowOnError"];

const HOOK_OPTIONS_TYPES: HookOptionsTypes = HookOptionsTypes {
    query: "type QueryHookOptions<THook> = THook extends (options: never, hookOptions?: { query?: infer TOptions }) => unknown
  ? NonNullable<TOptions>
  : never;
",
    mutation: "type MutationHookOptions<THook> = THook extends (hookOptions?: { mutation?: infer TOptions }) => unknown
  ? Omit<NonNullable<TOptions>, 'throwOnError'>
  : never;
",
};

const IMMUTABLE: &str = "{ revalidateIfStale: false, revalidateOnFocus: false, revalidateOnReconnect: false, refreshInterval: 0 }";

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SwrOptions {
    #[serde(default = "default_output")]
    pub output: PluginOutput,
    #[serde(default)]
    pub query: MethodGroupSetting,
    #[serde(default)]
    pub mutation: MethodGroupSetting,
    #[serde(default)]
    pub query_key: KeyOptions,
    #[serde(default)]
    pub mutation_key: KeyOptions,
    #[serde(default, deserialize_with = "specmint_hooks::not_null")]
    pub custom_options: Option<CustomOptions>,
    #[serde(default)]
    pub return_type: HookReturnType,
}

impl Default for SwrOptions {
    fn default() -> Self {
        Self {
            output: default_output(),
            query: MethodGroupSetting::default(),
            mutation: MethodGroupSetting::default(),
            query_key: KeyOptions::default(),
            mutation_key: KeyOptions::default(),
            custom_options: None,
            return_type: HookReturnType::default(),
        }
    }
}

fn default_output() -> PluginOutput {
    PluginOutput::new("hooks")
}

impl SwrOptions {
    pub fn from_config(config: &Config) -> Result<Self> {
        config.plugins.section_or_default(SwrPlugin.name())
    }

    pub fn settings(&self) -> Result<HookSettings> {
        HookSettings::new(
            SwrPlugin.name(),
            &self.output.path,
            &self.query,
            &self.mutation.or_import_path(MUTATION_IMPORT_PATH),
            QUERY_IMPORT_PATH,
        )?
        .with_keys(&self.query_key, &self.mutation_key)?
        .with_custom_options(self.custom_options.as_ref(), &reserved())
        .map(|settings| {
            settings
                .with_return_type(self.return_type)
                .with_bigint_keys()
        })
    }
}

fn reserved() -> Vec<&'static str> {
    LIBRARY_IMPORTS
        .iter()
        .chain(&LOCALS)
        .chain(&GLOBALS)
        .chain(&TYPE_PARAMETERS)
        .copied()
        .collect()
}

fn exports<'o>(operation: &'o HookOperation<'_, '_>) -> Vec<&'o str> {
    match operation.kind {
        HookKind::Query => operation
            .values(true)
            .into_iter()
            .chain(operation.types(true))
            .collect(),
        HookKind::Mutation => {
            let names = &operation.names.mutation;
            let mut exports = vec![names.key.as_str(), names.hook.as_str()];
            for type_name in [&names.key_type, &names.arg_type] {
                if !exports.contains(&type_name.as_str()) {
                    exports.push(type_name);
                }
            }
            exports
        }
    }
}

impl Plugin for SwrPlugin {
    fn name(&self) -> &'static str {
        "swr"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        &["ts", "client"]
    }

    fn options_schema(&self, generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        generator.subschema_for::<SwrOptions>()
    }

    fn check_options(&self, config: &Config) -> Result<()> {
        let options = SwrOptions::from_config(config)?;
        options.settings()?;
        check_return_type(
            self.name(),
            options.return_type,
            ClientOptions::from_config(config)?.return_type,
        )
    }

    fn output_files(&self, config: &Config) -> Result<Vec<PathBuf>> {
        SwrOptions::from_config(config)?.settings()?;
        Ok(Vec::new())
    }

    fn starter_files(&self, config: &Config) -> Result<Vec<StarterFile>> {
        Ok(SwrOptions::from_config(config)?
            .settings()?
            .starter_files(&config.output, true))
    }

    fn barrel_folder(&self, config: &Config) -> Result<Option<BarrelFolder>> {
        let settings = SwrOptions::from_config(config)?.settings()?;
        Ok(Some(BarrelFolder::new(settings.file(""))))
    }

    fn own_folder(&self, config: &Config) -> Result<Option<String>> {
        Ok(Some(SwrOptions::from_config(config)?.output.path))
    }

    fn declared_names(&self, ctx: &PluginContext<'_>) -> Result<Vec<Declaration>> {
        let options = SwrOptions::from_config(ctx.config)?;
        let namespace = TsOptions::from_config(ctx.config)?.type_namespace(|| Ok(Vec::new()))?;
        HookCore::new(ctx, options.settings()?, namespace)?.declarations_of(
            &reserved(),
            true,
            exports,
        )
    }

    fn warnings(&self, ctx: &PluginContext<'_>, _selected: &[&str]) -> Result<Vec<String>> {
        let options = SwrOptions::from_config(ctx.config)?;
        Ok(HookCore::new(ctx, options.settings()?, None)?.warnings(true))
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = SwrOptions::from_config(ctx.config)?;
        let namespace =
            TsOptions::from_config(ctx.config)?.type_namespace(|| self.declared_names(ctx))?;
        HookCore::new(ctx, options.settings()?, namespace)?.files(
            &ctx.config.output,
            true,
            &HOOK_OPTIONS_TYPES,
            |operation, file| match operation.kind {
                HookKind::Query => query(operation, file),
                HookKind::Mutation => mutation(operation, file),
            },
        )
    }
}

fn query(operation: &HookOperation<'_, '_>, file: &HookFile<'_>) -> String {
    let names = operation.names.query(QueryVariant::Query);
    let data = operation.data_type();
    let error = operation.error_type();
    let parameter =
        operation.options_parameter("options", &format!("Options<{}>", operation.options_type()));
    let mut out = file.imports(operation, &["SWRConfiguration", "SWRResponse"], "useSWR");
    out.push_str(&operation.query_key_helper(QueryVariant::Query));
    let _ = write!(
        out,
        "
export function {}({parameter}) {{
  return {{
    fetcher: {}(): Promise<{data}> => {},
  }};
}}

export function {}(
  {parameter},
  hookOptions: {{
    query?: Omit<SWRConfiguration<{data}, {error}>, 'fetcher'>;
    client?: {CLIENT_CONFIG};
    shouldFetch?: boolean;
    immutable?: boolean;
  }} = {{}},
): SWRResponse<{data}, {error}> {{
  const {{ query: queryConfig, client: config, shouldFetch = true, immutable = false }} = hookOptions;
",
        names.options,
        operation.async_keyword(),
        operation.client_call("{ ...options, throwOnError: true }"),
        names.hook,
    );
    let custom = file.custom_options(&mut out, operation, &names.hook);
    let _ = writeln!(
        out,
        "  return useSWR<{data}, {error}, {} | null>(shouldFetch ? {} : null, {{",
        names.key_type,
        operation.query_key_call(QueryVariant::Query, "options"),
    );
    if operation.return_type == HookReturnType::Full || operation.returns_blob {
        out.push_str("    compare: Object.is,\n");
    }
    if !custom.is_empty() {
        out.push_str("    ...customOptions,\n");
    }
    let _ = write!(
        out,
        "    ...(immutable ? {IMMUTABLE} : {{}}),
    ...queryConfig,
    ...{}({{ ...config, ...options }}),
  }});
}}
",
        names.options
    );
    out
}

fn mutation(operation: &HookOperation<'_, '_>, file: &HookFile<'_>) -> String {
    let names = &operation.names.mutation;
    let data = operation.data_type();
    let error = operation.error_type();
    let key = format!("{} | null", names.key_type);
    let arg = &names.arg_type;
    let arguments = if operation.options_required {
        operation.options_type().to_string()
    } else {
        format!("{} | undefined", operation.options_type())
    };
    let response = format!(
        "SWRMutationResponse<TThrowOnError extends true ? {data} : {data} | undefined, {error}, {key}, {arg}>"
    );
    let mut out = file.imports(
        operation,
        &["SWRMutationConfiguration", "SWRMutationResponse"],
        "useSWRMutation",
    );
    out.push_str(&operation.mutation_key_helper());
    let _ = write!(
        out,
        "
export type {} = ReturnType<typeof {}>;

export type {arg} = {arguments};

export function {}<TThrowOnError extends boolean = true>(
  hookOptions: {{
    mutation?: Omit<SWRMutationConfiguration<{data}, {error}, {key}, {arg}>, 'fetcher'> & {{ throwOnError?: TThrowOnError }};
    client?: {CLIENT_CONFIG};
    shouldFetch?: boolean;
  }} = {{}},
): {response} {{
  const {{ mutation: mutationConfig, client: config, shouldFetch = true }} = hookOptions;
",
        names.key_type, names.key, names.hook,
    );
    let custom = file.custom_options(&mut out, operation, &names.hook);
    let _ = write!(
        out,
        "  return useSWRMutation<{data}, {error}, {key}, {arg}, any>(
    shouldFetch ? {}() : null,
    {}(_key, {{ arg }}) => {},
    {{ {custom}...mutationConfig }},
  ) as {response};
}}
",
        names.key,
        operation.async_keyword(),
        operation.client_call("{ ...config, ...arg, throwOnError: true }"),
    );
    out
}
