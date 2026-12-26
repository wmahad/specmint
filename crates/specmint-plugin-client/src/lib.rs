use std::fmt::Write as _;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;

use specmint::adapter::{OperationNode, ParameterLocation, ParameterNode};
use specmint::config::{
    AffixNamingPatch, AffixNamingRule, CaseStyle, Config, OutputConfig, OverrideKind, PluginOutput,
};
use specmint::error::{Error, Result};
use specmint::naming::{AffixNames, AffixOverride, apply_affix_rule, property_key, quote};
use specmint::plugin::{OutputFile, Plugin, PluginContext};
use specmint::write::{import_between, import_specifier};
use specmint_plugin_ts::{OperationTypeNames, OperationTypes, TsOptions};

pub struct ClientPlugin;

const RUNTIME_DIR: &str = ".specmint";

const RUNTIME: [(&str, &str); 4] = [
    ("client.ts", include_str!("../templates/client.ts")),
    ("mediaTypes.ts", include_str!("../templates/mediaTypes.ts")),
    (
        "serializers.ts",
        include_str!("../templates/serializers.ts"),
    ),
    ("types.ts", include_str!("../templates/types.ts")),
];

const RUNTIME_TYPE_IMPORTS: [&str; 3] = ["Options", "RequestResult", "Unwrappable"];
const RUNTIME_VALUE_IMPORTS: [&str; 3] = ["client", "resolveThrowOnError", "withUnwrap"];

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ClientOptions {
    #[serde(default = "default_output")]
    pub output: PluginOutput,
    #[serde(rename = "baseURL", default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub naming: AffixNamingPatch,
    #[serde(default)]
    pub overrides: Vec<AffixOverride>,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            output: default_output(),
            base_url: None,
            naming: AffixNamingPatch::default(),
            overrides: Vec::new(),
        }
    }
}

fn default_output() -> PluginOutput {
    PluginOutput::new("clients")
}

fn default_naming() -> AffixNamingRule {
    AffixNamingRule {
        case: CaseStyle::CamelCase,
        prefix: String::new(),
        suffix: String::new(),
    }
}

#[derive(Debug)]
pub struct FunctionNames(AffixNames);

impl FunctionNames {
    pub fn name(&self, operation_id: &str) -> String {
        apply_affix_rule(operation_id, &self.0.rule_for(operation_id))
    }
}

impl ClientOptions {
    pub fn from_config(config: &Config) -> Result<Self> {
        let options: Self = config.plugins.section_or_default(ClientPlugin.name())?;
        if options.output.path.ends_with(".ts") {
            return Err(Error::config(format!(
                "plugins.client.output.path is a directory, one file per operation goes in it, but it is `{}`",
                options.output.path
            )));
        }
        Ok(options)
    }

    pub fn function_names(&self) -> Result<FunctionNames> {
        Ok(FunctionNames(AffixNames::new(
            default_naming().apply_patch(&self.naming),
            OverrideKind::OperationId,
            self.overrides.clone(),
            "plugins.client.overrides",
        )?))
    }

    fn file(&self, name: &str) -> String {
        let dir = self.output.path.trim_end_matches('/');
        if dir.is_empty() || dir == "." {
            name.to_string()
        } else {
            format!("{dir}/{name}")
        }
    }
}

fn runtime_file(name: &str) -> String {
    format!("{RUNTIME_DIR}/{name}")
}

fn is_generated(operation: &OperationNode) -> bool {
    operation.method.eq_ignore_ascii_case("get")
}

impl Plugin for ClientPlugin {
    fn name(&self) -> &'static str {
        "client"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        &["ts"]
    }

    fn options_schema(&self, generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        generator.subschema_for::<ClientOptions>()
    }

    fn check_options(&self, config: &Config) -> Result<()> {
        ClientOptions::from_config(config)?
            .function_names()
            .map(|_| ())
    }

    fn output_files(&self, config: &Config) -> Result<Vec<PathBuf>> {
        let options = ClientOptions::from_config(config)?;
        let mut files: Vec<PathBuf> = RUNTIME
            .iter()
            .map(|(name, _)| PathBuf::from(runtime_file(name)))
            .collect();
        files.push(PathBuf::from(runtime_file("config.ts")));
        files.push(PathBuf::from(options.file("index.ts")));
        Ok(files)
    }

    fn warnings(&self, ctx: &PluginContext<'_>, _selected: &[&str]) -> Result<Vec<String>> {
        let skipped: Vec<String> = ctx
            .spec
            .operations
            .iter()
            .filter(|operation| !is_generated(operation))
            .map(|operation| {
                format!(
                    "{} ({})",
                    operation.operation_id,
                    operation.method.to_ascii_uppercase()
                )
            })
            .collect();
        if skipped.is_empty() {
            return Ok(Vec::new());
        }
        Ok(vec![format!(
            "the client writes GET operations only for now, so it skipped {}",
            join_names(&skipped)
        )])
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = ClientOptions::from_config(ctx.config)?;
        let output = &ctx.config.output;
        let mut files: Vec<OutputFile> = RUNTIME
            .iter()
            .map(|(name, source)| OutputFile {
                relative_path: PathBuf::from(runtime_file(name)),
                contents: with_import_extension(output, source),
            })
            .collect();
        files.push(OutputFile {
            relative_path: PathBuf::from(runtime_file("config.ts")),
            contents: render_config(output, &options),
        });

        let ts_file = TsOptions::from_config(ctx.config)?.output.path;
        let names = options.function_names()?;
        let operation_types = OperationTypes::new(ctx.naming, ctx.spec);
        let mut barrel = String::new();
        let index = options.file("index.ts");
        for types in operation_types
            .iter()
            .filter(|types| is_generated(types.operation()))
        {
            let name = names.name(&types.operation().operation_id);
            let file = options.file(&format!("{name}.ts"));
            let _ = writeln!(
                barrel,
                "export {{ {name} }} from {};",
                quote(&import_between(output, &index, &file))
            );
            let contents = render_operation(
                types,
                &name,
                &import_between(output, &file, &runtime_file("client.ts")),
                &import_between(output, &file, &ts_file),
            );
            files.push(OutputFile {
                relative_path: PathBuf::from(file),
                contents,
            });
        }
        let _ = writeln!(
            barrel,
            "export * from {};",
            quote(&import_between(output, &index, &runtime_file("client.ts")))
        );
        files.push(OutputFile {
            relative_path: PathBuf::from(index),
            contents: barrel,
        });
        Ok(files)
    }
}

fn join_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn with_import_extension(output: &OutputConfig, source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    for line in source.split_inclusive('\n') {
        match line.split_once(" from '") {
            Some((head, rest)) if line.starts_with("import ") || line.starts_with("export ") => {
                let (specifier, tail) = rest.split_once('\'').unwrap_or((rest, ""));
                let _ = write!(
                    out,
                    "{head} from {}{tail}",
                    quote(&import_specifier(output, specifier))
                );
            }
            _ => out.push_str(line),
        }
    }
    out
}

fn render_config(output: &OutputConfig, options: &ClientOptions) -> String {
    let types = import_specifier(output, "./types.ts");
    let body = match &options.base_url {
        Some(base_url) => format!("{{\n  baseURL: {},\n}}", quote(base_url)),
        None => "{}".to_string(),
    };
    format!(
        "import type {{ ClientConfig }} from {};\n\nexport const defaultConfig: ClientConfig = {body};\n",
        quote(&types)
    )
}

fn render_operation(
    types: &OperationTypeNames<'_>,
    name: &str,
    runtime: &str,
    ts_file: &str,
) -> String {
    let operation = types.operation();
    let local = |import: &str| {
        if import == name {
            format!(
                "specmint{}{}",
                import[..1].to_ascii_uppercase(),
                &import[1..]
            )
        } else {
            import.to_string()
        }
    };
    let imports = |list: &[&str]| {
        list.iter()
            .map(|import| {
                let alias = local(import);
                if alias == *import {
                    alias
                } else {
                    format!("{import} as {alias}")
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let client = local("client");
    let options_type = types.options();
    let responses = types.responses();
    let options_required = operation
        .parameters
        .iter()
        .any(|p| p.required && p.location != ParameterLocation::Cookie);
    let default = if options_required { "" } else { " = {}" };
    let result = format!("RequestResult<{responses}, ThrowOnError>");

    let mut out = String::new();
    let _ = writeln!(
        out,
        "import type {{ {} }} from {};",
        imports(&RUNTIME_TYPE_IMPORTS),
        quote(runtime)
    );
    let _ = writeln!(
        out,
        "import type {{ {options_type}, {responses} }} from {};",
        quote(ts_file)
    );
    let _ = writeln!(
        out,
        "import {{ {} }} from {};",
        imports(&RUNTIME_VALUE_IMPORTS),
        quote(runtime)
    );
    out.push('\n');
    let _ = writeln!(
        out,
        "export function {name}<ThrowOnError extends boolean = true>("
    );
    let _ = writeln!(
        out,
        "  options: {}<{options_type}, ThrowOnError>{default},",
        local("Options")
    );
    let _ = writeln!(
        out,
        "): {}<{}> {{",
        local("Unwrappable"),
        result.replace("RequestResult", &local("RequestResult"))
    );
    let _ = writeln!(
        out,
        "  const {{ client: apiClient = {client}, ...config }} = options;"
    );
    out.push('\n');
    let result = result.replace("RequestResult", &local("RequestResult"));
    let _ = writeln!(out, "  return {}<{result}>(", local("withUnwrap"));
    let _ = writeln!(out, "    apiClient<{responses}, ThrowOnError>({{");
    let _ = writeln!(
        out,
        "      method: {},",
        quote(&operation.method.to_ascii_uppercase())
    );
    let _ = writeln!(out, "      url: {},", quote(&operation.path));
    let _ = writeln!(out, "      ...config,");
    if let Some(styles) = styles(&operation.parameters) {
        let _ = writeln!(out, "      styles: {styles},");
    }
    let _ = writeln!(
        out,
        "      throwOnError: {}(config.throwOnError, true),",
        local("resolveThrowOnError")
    );
    let _ = writeln!(out, "    }}),");
    let _ = writeln!(out, "  );");
    let _ = writeln!(out, "}}");
    out
}

fn styles(parameters: &[ParameterNode]) -> Option<String> {
    let groups = [
        ("path", ParameterLocation::Path),
        ("query", ParameterLocation::Query),
        ("header", ParameterLocation::Header),
    ];
    let entries: Vec<String> = groups
        .iter()
        .filter_map(|(key, location)| {
            let items: Vec<String> = parameters
                .iter()
                .filter(|p| p.location == *location)
                .filter_map(|p| {
                    let parts: Vec<String> = [
                        p.style
                            .map(|style| format!("style: {}", quote(style.as_str()))),
                        p.explode.map(|explode| format!("explode: {explode}")),
                        p.allow_reserved.then(|| "allowReserved: true".to_string()),
                    ]
                    .into_iter()
                    .flatten()
                    .collect();
                    (!parts.is_empty())
                        .then(|| format!("{}: {{ {} }}", property_key(&p.name), parts.join(", ")))
                })
                .collect();
            (!items.is_empty())
                .then(|| format!("{key}: {{ {}, ...config.styles?.{key} }}", items.join(", ")))
        })
        .collect();
    (!entries.is_empty()).then(|| format!("{{ ...config.styles, {} }}", entries.join(", ")))
}
