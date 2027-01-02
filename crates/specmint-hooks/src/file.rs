use std::fmt::Write as _;
use std::path::PathBuf;

use specmint::config::OutputConfig;
use specmint::error::Result;
use specmint::naming::quote;
use specmint::plugin::OutputFile;
use specmint::write::import_between;

use crate::{CustomHook, HOOK_OPTIONS, HookCore, HookKind, HookOperation};

pub const CLIENT_CONFIG: &str =
    "Omit<Options<Record<never, never>>, 'throwOnError' | 'contentType'>";

pub struct HookOptionsTypes {
    pub query: &'static str,
    pub mutation: &'static str,
}

pub const TANSTACK_HOOK_OPTIONS: HookOptionsTypes = HookOptionsTypes {
    query: "type QueryHookOptions<THook> = THook extends (options: never, hookOptions?: { query?: infer TOptions }) => unknown
  ? Omit<NonNullable<TOptions>, 'client' | 'queryKey' | 'select'>
  : never;
",
    mutation: "type MutationHookOptions<THook> = THook extends (hookOptions?: { mutation?: infer TOptions }) => unknown
  ? Omit<NonNullable<TOptions>, 'client' | 'mutationKey'>
  : never;
",
};

pub struct HookFile<'c> {
    runtime: String,
    client: String,
    ts_file: String,
    custom: Option<CustomImport<'c>>,
}

struct CustomImport<'c> {
    hook: &'c CustomHook,
    from: String,
    hook_options: String,
}

impl HookFile<'_> {
    pub fn has_custom_options(&self) -> bool {
        self.custom.is_some()
    }

    pub fn imports(
        &self,
        operation: &HookOperation<'_, '_>,
        library_types: &[&str],
        library_values: &str,
    ) -> String {
        let library = quote(&operation.import_path);
        let runtime = quote(&self.runtime);
        let client = quote(&self.client);
        let mut out = String::new();
        if !library_types.is_empty() {
            let _ = writeln!(
                out,
                "import type {{ {} }} from {library};",
                library_types.join(", ")
            );
        }
        let _ = writeln!(
            out,
            "import type {{ {} }} from {runtime};",
            operation.client_types().join(", ")
        );
        let ts_file = quote(&self.ts_file);
        let type_imports: Vec<String> = operation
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
        if let Some((name, _)) = operation.value_import() {
            let _ = writeln!(out, "import {{ {name} }} from {ts_file};");
        }
        if let Some(import) = operation.namespace_import() {
            let _ = writeln!(out, "{import} from {ts_file};");
        }
        if !library_values.is_empty() {
            let _ = writeln!(out, "import {library_values} from {library};");
        }
        let _ = writeln!(
            out,
            "import {{ {} }} from {client};",
            operation.client_function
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
        out.push('\n');
        out.push_str(&operation.local_types.source);
        out
    }

    pub fn custom_options(
        &self,
        out: &mut String,
        operation: &HookOperation<'_, '_>,
        hook: &str,
    ) -> &'static str {
        let Some(custom) = &self.custom else {
            return "";
        };
        let _ = writeln!(
            out,
            "  const customOptions: {HOOK_OPTIONS}[{}] | undefined = {};",
            quote(hook),
            custom.hook.call(hook, &operation.operation().operation_id)
        );
        "...customOptions, "
    }
}

impl HookCore<'_> {
    pub fn files(
        &self,
        output: &OutputConfig,
        hooks: bool,
        types: &HookOptionsTypes,
        render: impl Fn(&HookOperation<'_, '_>, &HookFile<'_>) -> String,
    ) -> Result<Vec<OutputFile>> {
        let path = |operation: &HookOperation<'_, '_>| {
            self.settings.file(&format!("{}.ts", operation.names.file))
        };
        let mut files = Vec::new();
        let operations = self.operations()?;
        let hook_options = self.settings.file(&format!("{HOOK_OPTIONS}.ts"));
        let custom = self.settings.custom_options.as_ref().filter(|_| hooks);
        for operation in &operations {
            let file = path(operation);
            let client_file = self
                .client
                .file(&format!("{}.ts", operation.client_function));
            let hook_file = HookFile {
                runtime: self.client.runtime_import(output, &file),
                client: import_between(output, &file, &client_file),
                ts_file: import_between(output, &file, &self.ts_file),
                custom: custom.map(|hook| CustomImport {
                    hook,
                    from: hook.import(output),
                    hook_options: import_between(output, &file, &hook_options),
                }),
            };
            files.push(OutputFile {
                contents: render(operation, &hook_file),
                relative_path: PathBuf::from(file),
            });
        }
        if custom.is_some() {
            files.push(OutputFile {
                contents: hook_options_file(&operations, types, |operation| {
                    import_between(output, &hook_options, &path(operation))
                }),
                relative_path: PathBuf::from(hook_options),
            });
        }
        Ok(files)
    }
}

fn hook_options_file(
    operations: &[HookOperation<'_, '_>],
    types: &HookOptionsTypes,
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
        (HookKind::Query, types.query),
        (HookKind::Mutation, types.mutation),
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
