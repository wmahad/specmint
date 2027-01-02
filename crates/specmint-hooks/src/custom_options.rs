use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;

use specmint::config::OutputConfig;
use specmint::error::{Error, Result};
use specmint::naming::{is_valid_var_name, quote};
use specmint::write::{StarterFile, file_in, from_output, import_between, import_specifier};

pub const HOOK_OPTIONS: &str = "HookOptions";

pub(crate) const CUSTOM_OPTIONS: &str = "customOptions";

const DEFAULT_NAME: &str = "useCustomHookOptions";

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CustomOptions {
    pub import_path: String,
    #[serde(default, deserialize_with = "crate::not_null")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomHook {
    pub import_path: String,
    pub name: String,
}

impl CustomHook {
    pub fn from_options(plugin: &str, options: &CustomOptions, reserved: &[&str]) -> Result<Self> {
        let at = format!("plugins.{plugin}.customOptions");
        if options.import_path.trim().is_empty() {
            return Err(Error::config(format!(
                "{at}.importPath is empty, but it names the module your options hook is in"
            )));
        }
        let name = options.name.as_deref().unwrap_or(DEFAULT_NAME);
        if !is_valid_var_name(name) {
            return Err(Error::config(format!(
                "{at}.name is `{name}`, which is not a name a function can have"
            )));
        }
        if reserved
            .iter()
            .chain(&[HOOK_OPTIONS, CUSTOM_OPTIONS])
            .any(|taken| *taken == name)
        {
            return Err(Error::config(format!(
                "{at}.name is `{name}`, which the generated hooks use themselves; rename your hook"
            )));
        }
        Ok(Self {
            import_path: options.import_path.clone(),
            name: name.to_string(),
        })
    }

    pub fn import(&self, output: &OutputConfig) -> String {
        let path = &self.import_path;
        match extension(path) {
            Some("cts" | "cjs") => path.clone(),
            Some("tsx" | "jsx") if output.extension.ts.as_str() == ".ts" => path.clone(),
            Some("tsx" | "jsx") => import_specifier(output, without_extension(path)),
            _ => import_specifier(output, path),
        }
    }

    pub fn call(&self, hook: &str, operation_id: &str) -> String {
        format!(
            "{}({{ hookName: {}, operationId: {} }})",
            self.name,
            quote(hook),
            quote(operation_id)
        )
    }

    pub(crate) fn file_name(&self) -> Option<&str> {
        without_extension(&self.import_path)
            .strip_prefix("./")
            .filter(|name| !name.contains('/'))
    }

    pub fn starter(
        &self,
        plugin: &str,
        folder: &str,
        output: &OutputConfig,
        needed: bool,
    ) -> Option<StarterFile> {
        let path = &self.import_path;
        if !path.starts_with("./") && !path.starts_with("../") {
            return None;
        }
        let extension = match extension(path) {
            Some("tsx" | "jsx") => "tsx",
            Some("mts" | "mjs") => "mts",
            Some("cts" | "cjs") => "cts",
            _ => "ts",
        };
        let stem = from_output(output, &file_in(folder, without_extension(path)));
        let file = format!("{stem}.{extension}");
        let alternatives = ["", "/index"]
            .into_iter()
            .flat_map(|index| {
                ["ts", "tsx", "js", "jsx", "mts", "mjs", "cts", "cjs"]
                    .map(|extension| format!("{stem}{index}.{extension}"))
            })
            .filter(|alternative| *alternative != file)
            .map(PathBuf::from)
            .collect();
        Some(StarterFile {
            option: format!("plugins.{plugin}.customOptions.importPath"),
            folder: PathBuf::from(folder),
            contents: self.starter_contents(&import_between(
                output,
                &file,
                &file_in(folder, &format!("{HOOK_OPTIONS}.ts")),
            )),
            path: PathBuf::from(file),
            alternatives,
            needed,
        })
    }

    fn starter_contents(&self, hook_options: &str) -> String {
        format!(
            "import type {{ {HOOK_OPTIONS} }} from {};

const options: Partial<{HOOK_OPTIONS}> = {{}};

export function {}<T extends keyof {HOOK_OPTIONS}>({{ hookName }}: {{ hookName: T; operationId: string }}): {HOOK_OPTIONS}[T] | undefined {{
  return options[hookName];
}}
",
            quote(hook_options),
            self.name
        )
    }
}

fn extension(path: &str) -> Option<&str> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let (_, extension) = name.rsplit_once('.')?;
    ["ts", "js", "tsx", "jsx", "mts", "mjs", "cts", "cjs"]
        .contains(&extension)
        .then_some(extension)
}

fn without_extension(path: &str) -> &str {
    match extension(path) {
        Some(extension) => &path[..path.len() - extension.len() - 1],
        None => path,
    }
}
