use std::fmt::Write as _;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;

use specmint::config::{Config, PluginOutput};
use specmint::error::Result;
use specmint::naming::{Declaration, quote};
use specmint::plugin::{OutputFile, Plugin, PluginContext};
use specmint::write::import_between;
use specmint_hooks::{
    CLIENT_TYPES, HookCore, HookKind, HookOperation, HookSettings, MethodGroupSetting,
};
use specmint_plugin_client::ClientReturnType;

pub struct ReactQueryPlugin;

const IMPORT_PATH: &str = "@tanstack/react-query";

const QUERY_IMPORTS: [&str; 6] = [
    "queryOptions",
    "useQuery",
    "QueryClient",
    "QueryKey",
    "UseQueryOptions",
    "UseQueryResult",
];

const MUTATION_IMPORTS: [&str; 5] = [
    "mutationOptions",
    "useMutation",
    "QueryClient",
    "UseMutationOptions",
    "UseMutationResult",
];

const GLOBALS: [&str; 1] = ["Error"];

const LOCALS: [&str; 10] = [
    "options",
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

const CLIENT_CONFIG: &str = "Omit<Options<Record<never, never>>, 'throwOnError' | 'contentType'>";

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
}

impl Default for ReactQueryOptions {
    fn default() -> Self {
        Self {
            output: default_output(),
            hooks: false,
            query: MethodGroupSetting::default(),
            mutation: MethodGroupSetting::default(),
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
        )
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
        ReactQueryOptions::from_config(config)?
            .settings()
            .map(|_| ())
    }

    fn output_files(&self, config: &Config) -> Result<Vec<PathBuf>> {
        let settings = ReactQueryOptions::from_config(config)?.settings()?;
        Ok(vec![PathBuf::from(settings.barrel())])
    }

    fn declared_names(&self, ctx: &PluginContext<'_>) -> Result<Vec<Declaration>> {
        let options = ReactQueryOptions::from_config(ctx.config)?;
        HookCore::new(ctx, options.settings()?)?.declarations(&reserved(), options.hooks)
    }

    fn warnings(&self, ctx: &PluginContext<'_>, _selected: &[&str]) -> Result<Vec<String>> {
        let options = ReactQueryOptions::from_config(ctx.config)?;
        Ok(HookCore::new(ctx, options.settings()?)?.warnings())
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = ReactQueryOptions::from_config(ctx.config)?;
        let core = HookCore::new(ctx, options.settings()?)?;
        let output = &ctx.config.output;
        let index = core.settings.barrel();
        let mut barrel = String::new();
        let mut files = Vec::new();
        for operation in core.operations()? {
            let file = core.settings.file(&format!("{}.ts", operation.names.file));
            let from = quote(&import_between(output, &index, &file));
            let _ = writeln!(
                barrel,
                "export {{ {} }} from {from};",
                operation
                    .names
                    .values(operation.kind, options.hooks)
                    .join(", ")
            );
            let types = operation.names.types(operation.kind);
            if !types.is_empty() {
                let _ = writeln!(
                    barrel,
                    "export type {{ {} }} from {from};",
                    types.join(", ")
                );
            }
            let render = Render {
                operation: &operation,
                hooks: options.hooks,
                return_type: core.client.return_type,
                client: import_between(output, &file, &core.client_barrel),
                ts_file: import_between(output, &file, &core.ts_file),
            };
            files.push(OutputFile {
                relative_path: PathBuf::from(file),
                contents: render.file(),
            });
        }
        files.push(OutputFile {
            relative_path: PathBuf::from(index),
            contents: barrel,
        });
        Ok(files)
    }
}

struct Render<'r, 't, 'a> {
    operation: &'r HookOperation<'t, 'a>,
    hooks: bool,
    return_type: ClientReturnType,
    client: String,
    ts_file: String,
}

impl Render<'_, '_, '_> {
    fn file(&self) -> String {
        let kind = self.operation.kind;
        let (types, values): (&[&str], &[&str]) = match (kind, self.hooks) {
            (HookKind::Query, true) => (
                &[
                    "QueryClient",
                    "QueryKey",
                    "UseQueryOptions",
                    "UseQueryResult",
                ],
                &["queryOptions", "useQuery"],
            ),
            (HookKind::Query, false) => (&[], &["queryOptions"]),
            (HookKind::Mutation, true) => (
                &["QueryClient", "UseMutationOptions", "UseMutationResult"],
                &["mutationOptions", "useMutation"],
            ),
            (HookKind::Mutation, false) => (&[], &["mutationOptions"]),
        };
        let library = quote(&self.operation.import_path);
        let client = quote(&self.client);
        let mut out = String::new();
        if !types.is_empty() {
            let _ = writeln!(
                out,
                "import type {{ {} }} from {library};",
                types.join(", ")
            );
        }
        let _ = writeln!(
            out,
            "import type {{ {} }} from {client};",
            CLIENT_TYPES.join(", ")
        );
        let _ = writeln!(
            out,
            "import type {{ {}, {} }} from {};",
            self.operation.options_type(),
            self.operation.responses_type(),
            quote(&self.ts_file)
        );
        let _ = writeln!(out, "import {{ {} }} from {library};", values.join(", "));
        let _ = writeln!(
            out,
            "import {{ {} }} from {client};",
            self.operation.client_function
        );
        out.push('\n');
        match kind {
            HookKind::Query => self.query(&mut out),
            HookKind::Mutation => self.mutation(&mut out),
        }
        out
    }

    fn query(&self, out: &mut String) {
        let operation = self.operation;
        let names = &operation.names;
        let data = operation.data_type();
        let error = operation.error_type();
        let key = &names.query_key_type;
        let options = format!("Options<{}>", operation.options_type());
        out.push_str(&operation.query_key_helper());
        let _ = write!(
            out,
            "\nexport function {}<TData = {data}>({}) {{\n",
            names.query_options,
            operation.options_parameter("options", &options)
        );
        let _ = writeln!(
            out,
            "  return queryOptions<{data}, {error}, TData, {key}>({{"
        );
        let _ = writeln!(
            out,
            "    queryKey: {},",
            operation.query_key_call("options")
        );
        let _ = writeln!(
            out,
            "    queryFn: {}({{ signal }}) => {},",
            async_keyword(self.return_type),
            operation.client_call(
                "{ ...options, signal, throwOnError: true }",
                self.return_type
            )
        );
        out.push_str("  });\n}\n");
        if !self.hooks {
            return;
        }
        let _ = write!(
            out,
            "\nexport function {}<TData = {data}, TQueryKey extends QueryKey = {key}>(\n  {},\n  hookOptions: {{\n    query?: Partial<Omit<UseQueryOptions<{data}, {error}, TData, TQueryKey>, 'queryFn'>> & {{ client?: QueryClient }};\n    client?: {CLIENT_CONFIG};\n  }} = {{}},\n): UseQueryResult<TData, {error}> & {{ queryKey: TQueryKey }} {{\n",
            names.hook,
            operation.options_parameter("options", &options)
        );
        out.push_str(
            "  const { query: { client: queryClient, ...queryConfig } = {}, client: config } = hookOptions;\n",
        );
        let _ = writeln!(
            out,
            "  const factory = {}<TData>({{ ...config, ...options }});",
            names.query_options
        );
        out.push_str(
            "  const queryKey = (queryConfig.queryKey ?? factory.queryKey) as TQueryKey;\n",
        );
        let _ = writeln!(
            out,
            "  return Object.assign(useQuery({{ ...factory, ...queryConfig, queryKey }} as UseQueryOptions<{data}, {error}, TData, TQueryKey>, queryClient), {{ queryKey }});\n}}"
        );
    }

    fn mutation(&self, out: &mut String) {
        let operation = self.operation;
        let names = &operation.names;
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
            names.mutation_options
        );
        let _ = writeln!(
            out,
            "  return mutationOptions<{data}, {error}, {variables}, TContext>({{"
        );
        let _ = writeln!(out, "    mutationKey: {}(),", names.mutation_key);
        let _ = writeln!(
            out,
            "    mutationFn: {}(variables) => {},",
            async_keyword(self.return_type),
            operation.client_call(
                "{ ...config, ...variables, throwOnError: true }",
                self.return_type
            )
        );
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
        let _ = writeln!(
            out,
            "  return useMutation({{ ...{}<TContext>(config), ...mutationConfig, mutationKey: mutationConfig.mutationKey ?? {}() }}, queryClient);\n}}",
            names.mutation_options, names.mutation_key
        );
    }
}

fn async_keyword(return_type: ClientReturnType) -> &'static str {
    if return_type.client_call_is_async() {
        "async "
    } else {
        ""
    }
}
