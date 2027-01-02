use std::fmt::Write as _;
use std::path::PathBuf;

use specmint::config::OutputConfig;
use specmint::error::Result;
use specmint::naming::quote;
use specmint::plugin::OutputFile;
use specmint::write::import_between;

use crate::{CustomHook, HOOK_OPTIONS, HookCore, HookKind, HookOperation, QueryVariant};

pub const CLIENT_CONFIG: &str =
    "Omit<Options<Record<never, never>>, 'throwOnError' | 'contentType'>";

const QUERY_HOOK_OPTIONS: &str = "type QueryHookOptions<THook> = THook extends (options: never, hookOptions?: { query?: infer TOptions }) => unknown
  ? Omit<NonNullable<TOptions>, 'client' | 'queryKey' | 'select'>
  : never;
";

const MUTATION_HOOK_OPTIONS: &str = "type MutationHookOptions<THook> = THook extends (hookOptions?: { mutation?: infer TOptions }) => unknown
  ? Omit<NonNullable<TOptions>, 'client' | 'mutationKey'>
  : never;
";

pub struct HookFile<'r, 't, 'a> {
    pub path: String,
    pub operation: &'r HookOperation<'t, 'a>,
    pub hooks: bool,
    runtime: String,
    client: String,
    ts_file: String,
    custom: Option<CustomImport<'r>>,
}

struct CustomImport<'r> {
    hook: &'r CustomHook,
    from: String,
    hook_options: String,
}

impl HookFile<'_, '_, '_> {
    pub fn contents(
        &self,
        types: &[&str],
        values: &[&str],
        query: impl Fn(&mut String, QueryVariant),
        mutation: impl Fn(&mut String),
    ) -> String {
        let operation = self.operation;
        let mut out = self.imports(types, values);
        out.push('\n');
        out.push_str(&operation.local_types.source);
        match operation.kind {
            HookKind::Query => {
                out.push_str(operation.key_helper());
                for (position, variant) in operation.variants(self.hooks).into_iter().enumerate() {
                    if position > 0 {
                        out.push('\n');
                    }
                    query(&mut out, variant);
                }
            }
            HookKind::Mutation => mutation(&mut out),
        }
        out
    }

    fn imports(&self, types: &[&str], values: &[&str]) -> String {
        let library = quote(&self.operation.import_path);
        let runtime = quote(&self.runtime);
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
            "import type {{ {} }} from {runtime};",
            self.operation.client_types().join(", ")
        );
        let ts_file = quote(&self.ts_file);
        let type_imports: Vec<String> = self
            .operation
            .type_imports()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        if !type_imports.is_empty() {
            let _ = writeln!(
                out,
                "import type {{ {} }} from {ts_file};",
                type_imports.join(", ")
            );
        }
        if let Some((name, _)) = self.operation.value_import() {
            let _ = writeln!(out, "import {{ {name} }} from {ts_file};");
        }
        if let Some(import) = self.operation.namespace_import() {
            let _ = writeln!(out, "{import} from {ts_file};");
        }
        if !values.is_empty() {
            let _ = writeln!(out, "import {{ {} }} from {library};", values.join(", "));
        }
        let _ = writeln!(
            out,
            "import {{ {} }} from {client};",
            self.operation.client_function
        );
        if let Some(custom) = &self.custom {
            let _ = writeln!(
                out,
                "import type {{ {HOOK_OPTIONS} }} from {};",
                quote(&custom.hook_options)
            );
            let _ = writeln!(
                out,
                "import {{ {} }} from {};",
                custom.hook.name,
                quote(&custom.from)
            );
        }
        out
    }

    pub fn has_custom_options(&self) -> bool {
        self.custom.is_some()
    }

    pub fn custom_options(&self, out: &mut String, hook: &str) -> &'static str {
        let Some(custom) = &self.custom else {
            return "";
        };
        let _ = writeln!(
            out,
            "  const customOptions: {HOOK_OPTIONS}[{}] | undefined = {};",
            quote(hook),
            custom
                .hook
                .call(hook, &self.operation.operation().operation_id)
        );
        "...customOptions, "
    }
}

impl HookCore<'_> {
    pub fn files(
        &self,
        output: &OutputConfig,
        hooks: bool,
        render: impl Fn(&HookFile<'_, '_, '_>) -> String,
    ) -> Result<Vec<OutputFile>> {
        let operations = self.operations()?;
        let hook_options = self.settings.file(&format!("{HOOK_OPTIONS}.ts"));
        let custom = self.settings.custom_options.as_ref().filter(|_| hooks);
        let file_of = |operation: &HookOperation<'_, '_>| {
            self.settings.file(&format!("{}.ts", operation.names.file))
        };
        let mut files = Vec::new();
        for operation in &operations {
            let path = file_of(operation);
            let client_file = self
                .client
                .file(&format!("{}.ts", operation.client_function));
            let file = HookFile {
                operation,
                hooks,
                runtime: self.client.runtime_import(output, &path),
                client: import_between(output, &path, &client_file),
                ts_file: import_between(output, &path, &self.ts_file),
                custom: custom.map(|hook| CustomImport {
                    hook,
                    from: hook.import(output),
                    hook_options: import_between(output, &path, &hook_options),
                }),
                path,
            };
            files.push(OutputFile {
                contents: render(&file),
                relative_path: PathBuf::from(file.path),
            });
        }
        if custom.is_some() {
            files.push(OutputFile {
                contents: hook_options_file(&operations, |operation| {
                    import_between(output, &hook_options, &file_of(operation))
                }),
                relative_path: PathBuf::from(hook_options),
            });
        }
        Ok(files)
    }
}

fn hook_options_file(
    operations: &[HookOperation<'_, '_>],
    import: impl Fn(&HookOperation<'_, '_>) -> String,
) -> String {
    let mut out = String::new();
    let mut entries = String::new();
    for operation in operations {
        let (hooks, helper) = match operation.kind {
            HookKind::Query => (
                operation
                    .variants(true)
                    .into_iter()
                    .map(|variant| operation.names.query(variant).hook.as_str())
                    .collect(),
                "QueryHookOptions",
            ),
            HookKind::Mutation => (
                vec![operation.names.mutation.hook.as_str()],
                "MutationHookOptions",
            ),
        };
        let _ = writeln!(
            out,
            "import type {{ {} }} from {};",
            hooks.join(", "),
            quote(&import(operation))
        );
        for hook in hooks {
            let _ = writeln!(entries, "  {hook}: {helper}<typeof {hook}>;");
        }
    }
    for (kind, helper) in [
        (HookKind::Query, QUERY_HOOK_OPTIONS),
        (HookKind::Mutation, MUTATION_HOOK_OPTIONS),
    ] {
        if operations.iter().any(|operation| operation.kind == kind) {
            out.push('\n');
            out.push_str(helper);
        }
    }
    if !out.is_empty() {
        out.push('\n');
    }
    let _ = writeln!(out, "export type {HOOK_OPTIONS} = {{\n{entries}}};");
    out
}
