use std::fmt::Write as _;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;

use specmint::adapter::{MediaType, OperationNode, ParameterLocation, ParameterNode};
use specmint::config::{
    AffixNamingPatch, AffixNamingRule, CaseStyle, Config, OutputConfig, OverrideKind, PluginOutput,
};
use specmint::error::{Error, Result};
use specmint::naming::{
    AffixNames, AffixOverride, Declaration, Naming, Scope, Slot, apply_affix_rule_with_suffix,
    property_key, quote,
};
use specmint::plugin::{OutputFile, Plugin, PluginContext};
use specmint::write::{import_between, import_specifier};
use specmint_plugin_ts::{OperationTypeNames, OperationTypes, TsOptions};

pub struct ClientPlugin;

const RUNTIME_DIR: &str = ".specmint";

const RUNTIME: [(&str, &str); 5] = [
    ("client.ts", include_str!("../templates/client.ts")),
    ("mediaTypes.ts", include_str!("../templates/mediaTypes.ts")),
    (
        "serializers.ts",
        include_str!("../templates/serializers.ts"),
    ),
    ("transport.ts", include_str!("../templates/transport.ts")),
    ("types.ts", include_str!("../templates/types.ts")),
];

const EXTENSION_PLACEHOLDER: &str = "{{ext}}";

const BARREL_NAME: &str = "index";

fn barrel_runtime_exports() -> impl Iterator<Item = &'static str> {
    RUNTIME
        .iter()
        .filter(|(file, _)| matches!(*file, "client.ts" | "types.ts"))
        .flat_map(|(_, source)| source.lines())
        .filter_map(|line| line.strip_prefix("export "))
        .flat_map(exported_names)
}

fn exported_names(declaration: &'static str) -> Vec<&'static str> {
    let braces = declaration
        .strip_prefix("type {")
        .or_else(|| declaration.strip_prefix('{'));
    if let Some(list) = braces {
        return list
            .split('}')
            .next()
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .collect();
    }
    let mut words = declaration.split(|c: char| !c.is_alphanumeric() && c != '_');
    match words.next() {
        Some("type" | "const" | "function" | "class") => words.next().into_iter().collect(),
        _ => Vec::new(),
    }
}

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
        self.suffixed(operation_id, "")
    }

    fn declared(&self, naming: &Naming, index: usize, operation_id: &str) -> String {
        self.suffixed(operation_id, &naming.dedupe(&function_slot(index)))
    }

    fn suffixed(&self, operation_id: &str, dedupe: &str) -> String {
        apply_affix_rule_with_suffix(operation_id, dedupe, &self.0.rule_for(operation_id))
    }
}

fn function_slot(index: usize) -> Slot {
    Slot::operation(index, "client function")
}

fn generated_operations<'t, 'a>(
    operation_types: &'t OperationTypes<'a>,
) -> impl Iterator<Item = (usize, &'t OperationTypeNames<'a>)> {
    operation_types
        .iter()
        .enumerate()
        .filter(|(_, types)| is_generated(types.operation()))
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

    fn declared_names(&self, ctx: &PluginContext<'_>) -> Result<Vec<Declaration>> {
        let options = ClientOptions::from_config(ctx.config)?;
        let names = options.function_names()?;
        let barrel = Scope::File(options.file("index.ts"));
        let file_names = Scope::FileNames(options.file(""));
        let mut declarations = vec![Declaration::new(
            file_names.clone(),
            BARREL_NAME,
            Slot::Reserved,
        )];
        declarations.extend(
            barrel_runtime_exports()
                .map(|name| Declaration::new(barrel.clone(), name, Slot::Reserved)),
        );
        let operation_types = OperationTypes::new(ctx.naming, ctx.spec);
        for (index, types) in generated_operations(&operation_types) {
            let name = names.declared(ctx.naming, index, &types.operation().operation_id);
            let slot = function_slot(index);
            let file = Scope::File(options.file(&format!("{name}.ts")));
            declarations.push(Declaration::new(barrel.clone(), &name, slot.clone()));
            declarations.push(Declaration::new(file_names.clone(), &name, slot.clone()));
            declarations.push(Declaration::new(file.clone(), &name, slot));
            for type_name in [types.options_name(), types.responses_name()] {
                declarations.push(Declaration::new(
                    file.clone(),
                    &type_name.name,
                    type_name.slot.clone(),
                ));
            }
        }
        Ok(declarations)
    }

    fn warnings(&self, ctx: &PluginContext<'_>, _selected: &[&str]) -> Result<Vec<String>> {
        let mut warnings: Vec<String> = ctx
            .spec
            .operations
            .iter()
            .filter(|operation| !is_generated(operation))
            .map(|operation| {
                format!(
                    "the client writes GET operations only for now, so it skipped {} ({})",
                    operation.operation_id,
                    operation.method.to_ascii_uppercase()
                )
            })
            .collect();
        let generated: Vec<&OperationNode> = ctx
            .spec
            .operations
            .iter()
            .filter(|operation| is_generated(operation))
            .collect();
        for operation in generated {
            if operation.request_body.is_some() {
                warnings.push(format!(
                    "the client sends no body with a GET request, so the request body of {} is not sent",
                    operation.operation_id
                ));
            }
            for parameter in &operation.parameters {
                let Some(content_type) = &parameter.content_type else {
                    continue;
                };
                let media_type = MediaType::parse(content_type);
                if !media_type.is_json() && media_type.essence() != "text/plain" {
                    warnings.push(format!(
                        "the client cannot encode {content_type}, so the {} parameter {} of {} is sent by its style instead",
                        location_name(parameter.location),
                        parameter.name,
                        operation.operation_id
                    ));
                }
            }
        }
        Ok(warnings)
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = ClientOptions::from_config(ctx.config)?;
        let output = &ctx.config.output;
        let mut files: Vec<OutputFile> = RUNTIME
            .iter()
            .map(|(name, source)| OutputFile {
                relative_path: PathBuf::from(runtime_file(name)),
                contents: source.replace(EXTENSION_PLACEHOLDER, output.extension.ts.as_str()),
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
        for (position, types) in generated_operations(&operation_types) {
            let name = names.declared(ctx.naming, position, &types.operation().operation_id);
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

fn location_name(location: ParameterLocation) -> &'static str {
    match location {
        ParameterLocation::Path => "path",
        ParameterLocation::Query => "query",
        ParameterLocation::Header => "header",
        ParameterLocation::Cookie => "cookie",
    }
}

fn base_url_literal(base_url: &str) -> String {
    let is_expression = base_url
        .split_once("${")
        .is_some_and(|(_, rest)| rest.contains('}'));
    if is_expression {
        format!("`{}`", base_url.replace('`', "\\`"))
    } else {
        quote(base_url)
    }
}

fn render_config(output: &OutputConfig, options: &ClientOptions) -> String {
    let types = import_specifier(output, "./types.ts");
    let body = match &options.base_url {
        Some(base_url) => format!("{{\n  baseURL: {},\n}}", base_url_literal(base_url)),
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
    let options_type = types.options();
    let responses = types.responses();
    let options_required = operation.request_body_required && operation.request_body.is_some()
        || operation
            .parameters
            .iter()
            .any(|p| p.required && p.location != ParameterLocation::Cookie);
    let default = if options_required { "" } else { " = {}" };
    let result = format!("RequestResult<{responses}, ThrowOnError>");

    let mut out = String::new();
    let _ = writeln!(
        out,
        "import type {{ {} }} from {};",
        RUNTIME_TYPE_IMPORTS.join(", "),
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
        RUNTIME_VALUE_IMPORTS.join(", "),
        quote(runtime)
    );
    out.push('\n');
    let _ = writeln!(
        out,
        "export function {name}<ThrowOnError extends boolean = true>("
    );
    let _ = writeln!(
        out,
        "  options: Options<{options_type}, ThrowOnError>{default},"
    );
    let _ = writeln!(out, "): Unwrappable<{result}> {{");
    let _ = writeln!(
        out,
        "  const {{ client: apiClient = client, ...config }} = options;"
    );
    out.push('\n');
    let _ = writeln!(out, "  return withUnwrap<{result}>(");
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
        "      throwOnError: resolveThrowOnError(config.throwOnError, true),"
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
        ("cookie", ParameterLocation::Cookie),
    ];
    let entries: Vec<String> = groups
        .iter()
        .filter_map(|(key, location)| {
            let items: Vec<String> = parameters
                .iter()
                .filter(|p| p.location == *location)
                .filter_map(|p| {
                    let parts: Vec<String> = match &p.content_type {
                        Some(content_type) if MediaType::parse(content_type).is_json() => {
                            vec![format!("contentType: {}", quote(content_type))]
                        }
                        _ => [
                            p.style
                                .map(|style| format!("style: {}", quote(style.as_str()))),
                            p.explode.map(|explode| format!("explode: {explode}")),
                            p.allow_reserved.then(|| "allowReserved: true".to_string()),
                        ]
                        .into_iter()
                        .flatten()
                        .collect(),
                    };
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
