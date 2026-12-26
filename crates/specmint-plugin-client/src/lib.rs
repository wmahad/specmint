use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;

use specmint::adapter::{
    BodyEncoding, MediaContent, MediaType, OperationNode, ParameterLocation, ParameterNode,
    PrimitiveKind, SchemaNode,
};
use specmint::config::{
    AffixNamingPatch, AffixNamingRule, CaseStyle, Config, OutputConfig, OverrideKind, PluginOutput,
};
use specmint::error::{Error, Result};
use specmint::naming::{AffixNames, AffixOverride, apply_affix_rule, property_key, quote};
use specmint::plugin::{OutputFile, Plugin, PluginContext};
use specmint::write::{import_between, import_specifier};
use specmint_plugin_ts::{
    OperationTypeNames, OperationTypes, TsOptions, binary_types_named_in_form_body,
};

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

struct FormMediaType {
    content_type: &'static str,
    value: &'static str,
    module: &'static str,
    source: &'static str,
}

const FORM_MEDIA_TYPES: [FormMediaType; 2] = [
    FormMediaType {
        content_type: "application/x-www-form-urlencoded",
        value: "urlencoded",
        module: "mediaTypes/urlencoded.ts",
        source: include_str!("../templates/mediaTypes/urlencoded.ts"),
    },
    FormMediaType {
        content_type: "multipart/form-data",
        value: "multipartFormData",
        module: "mediaTypes/formData.ts",
        source: include_str!("../templates/mediaTypes/formData.ts"),
    },
];

const EXTENSION_PLACEHOLDER: &str = "{{ext}}";

const BARREL_NAME: &str = "index";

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

    fn assign(&self, operations: &[&OperationNode]) -> Vec<String> {
        let mut taken = HashSet::from([BARREL_NAME.to_string()]);
        operations
            .iter()
            .map(|operation| {
                let wanted = self.name(&operation.operation_id);
                let mut name = wanted.clone();
                let mut counter = 2;
                while !taken.insert(name.to_ascii_lowercase()) {
                    name = format!("{wanted}{counter}");
                    counter += 1;
                }
                name
            })
            .collect()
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

fn sends_body(operation: &OperationNode) -> bool {
    !operation.request_content.is_empty()
        && !["get", "head"]
            .iter()
            .any(|method| operation.method.eq_ignore_ascii_case(method))
}

fn is_form(media_type: &MediaType) -> bool {
    media_type.is_form_urlencoded() || media_type.is_multipart_form()
}

fn body_encoding(operation: &OperationNode) -> Option<&MediaContent> {
    let mut encoded = operation
        .request_content
        .iter()
        .filter(|content| is_form(&content.media_type()) && !content.encoding.is_empty());
    let first = encoded.next()?;
    let default = operation.default_request_content();
    Some(
        default
            .filter(|content| is_form(&content.media_type()) && !content.encoding.is_empty())
            .unwrap_or(first),
    )
}

fn has_encoder(content: &MediaContent) -> bool {
    let media_type = content.media_type();
    let essence = media_type.essence();
    let is_string = matches!(
        content.schema,
        Some(SchemaNode::Primitive {
            primitive: PrimitiveKind::String,
            ..
        })
    );
    if essence.contains('*') {
        return false;
    }
    media_type.is_json()
        || is_form(&media_type)
        || media_type.is_binary()
        || is_string
        || (essence.starts_with("text/")
            && !["xml", "yaml", "x-yaml", "csv"]
                .iter()
                .any(|suffix| media_type.subtype() == *suffix))
}

fn form_media_types(spec: &specmint::adapter::ParsedSpec) -> Vec<&'static FormMediaType> {
    FORM_MEDIA_TYPES
        .iter()
        .filter(|form| {
            spec.operations
                .iter()
                .filter(|operation| sends_body(operation))
                .flat_map(|operation| &operation.request_content)
                .any(|content| content.media_type().essence() == form.content_type)
        })
        .collect()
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
        let options = ClientOptions::from_config(ctx.config)?;
        let strip_readonly = TsOptions::from_config(ctx.config)?.strip_readonly;
        let mut warnings = Vec::new();
        let operations: Vec<&OperationNode> = ctx.spec.operations.iter().collect();
        let names = options.function_names()?;
        for (operation, name) in operations.iter().zip(names.assign(&operations)) {
            let id = &operation.operation_id;
            let wanted = names.name(id);
            if name != wanted {
                warnings.push(format!(
                    "the client function for {id} is named {name}, because {wanted} is not available"
                ));
            }
            if operation.request_body.is_some() && !sends_body(operation) {
                warnings.push(format!(
                    "the client sends no body with a {} request, so the request body of {id} is not sent",
                    operation.method.to_ascii_uppercase()
                ));
            }
            if sends_body(operation) {
                warnings.extend(body_warnings(operation, &ctx.spec.schemas, strip_readonly));
            }
            for parameter in &operation.parameters {
                let Some(content_type) = &parameter.content_type else {
                    continue;
                };
                let media_type = MediaType::parse(content_type);
                if !media_type.is_json() && media_type.essence() != "text/plain" {
                    warnings.push(format!(
                        "the client cannot encode {content_type}, so the {} parameter {} of {id} is sent by its style instead",
                        location_name(parameter.location),
                        parameter.name,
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
        let forms = form_media_types(ctx.spec);
        files.extend(forms.iter().map(|form| {
            OutputFile {
                relative_path: PathBuf::from(runtime_file(form.module)),
                contents: form
                    .source
                    .replace(EXTENSION_PLACEHOLDER, output.extension.ts.as_str()),
            }
        }));
        files.push(OutputFile {
            relative_path: PathBuf::from(runtime_file("config.ts")),
            contents: render_config(output, &options, &forms),
        });

        let ts_file = TsOptions::from_config(ctx.config)?.output.path;
        let names = options.function_names()?;
        let operation_types = OperationTypes::new(ctx.naming, ctx.spec);
        let mut barrel = String::new();
        let index = options.file("index.ts");
        let generated: Vec<&OperationTypeNames<'_>> = operation_types.iter().collect();
        let operations: Vec<&OperationNode> =
            generated.iter().map(|types| types.operation()).collect();
        for (types, name) in generated.iter().zip(names.assign(&operations)) {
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

fn render_config(
    output: &OutputConfig,
    options: &ClientOptions,
    forms: &[&FormMediaType],
) -> String {
    let mut imports = format!(
        "import type {{ ClientConfig }} from {};\n",
        quote(&import_specifier(output, "./types.ts"))
    );
    let mut sorted = forms.to_vec();
    sorted.sort_by_key(|form| form.module);
    for form in sorted {
        let _ = writeln!(
            imports,
            "import {{ {} }} from {};",
            form.value,
            quote(&import_specifier(output, &format!("./{}", form.module)))
        );
    }
    let mut entries = Vec::new();
    if let Some(base_url) = &options.base_url {
        entries.push(format!("  baseURL: {},", base_url_literal(base_url)));
    }
    if !forms.is_empty() {
        let media_types: Vec<String> = forms
            .iter()
            .map(|form| format!("{}: {}", quote(form.content_type), form.value))
            .collect();
        entries.push(format!("  mediaTypes: {{ {} }},", media_types.join(", ")));
    }
    let body = if entries.is_empty() {
        "{}".to_string()
    } else {
        format!("{{\n{}\n}}", entries.join("\n"))
    };
    format!("{imports}\nexport const defaultConfig: ClientConfig = {body};\n")
}

fn body_warnings(
    operation: &OperationNode,
    schemas: &specmint::adapter::SchemaMap,
    strip_readonly: bool,
) -> Vec<String> {
    let id = &operation.operation_id;
    let mut warnings: Vec<String> = operation
        .request_content
        .iter()
        .filter(|content| !has_encoder(content))
        .map(|content| {
            format!(
                "the client has no encoder for {}, so {id} sends that body only when it is already encoded, such as a string or Blob, or when mediaTypes['{}'].encode is set",
                content.content_type,
                content.media_type().essence()
            )
        })
        .collect();
    if let Some(chosen) = body_encoding(operation) {
        warnings.extend(
            operation
                .request_content
                .iter()
                .filter(|content| {
                    is_form(&content.media_type())
                        && !content.encoding.is_empty()
                        && content.encoding != chosen.encoding
                })
                .map(|content| {
                    format!(
                        "the client applies the encoding of one request content type per operation, so {id} uses the {} encoding and ignores the one of {}",
                        chosen.content_type, content.content_type
                    )
                }),
        );
    }
    for content in &operation.request_content {
        let (true, Some(schema)) = (content.media_type().is_multipart_form(), &content.schema)
        else {
            continue;
        };
        warnings.extend(
            binary_types_named_in_form_body(schema, schemas, strip_readonly)
                .into_iter()
                .map(|name| {
                    format!(
                        "the multipart body of {id} refers to {name}, whose binary properties are typed as string, so a Blob or File passed for one needs a cast"
                    )
                }),
        );
    }
    warnings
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
    let options_required = operation.request_body_required && operation.request_body.is_some()
        || operation
            .parameters
            .iter()
            .any(|p| p.required && p.location != ParameterLocation::Cookie);
    let default = if options_required { "" } else { " = {}" };
    let result = format!("{}<{responses}, ThrowOnError>", local("RequestResult"));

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
    let _ = writeln!(out, "): {}<{result}> {{", local("Unwrappable"));
    let _ = writeln!(
        out,
        "  const {{ client: apiClient = {client}, ...config }} = options;"
    );
    out.push('\n');
    let _ = writeln!(out, "  return {}<{result}>(", local("withUnwrap"));
    let _ = writeln!(out, "    apiClient<{responses}, ThrowOnError>({{");
    let _ = writeln!(
        out,
        "      method: {},",
        quote(&operation.method.to_ascii_uppercase())
    );
    let _ = writeln!(out, "      url: {},", quote(&operation.path));
    if let Some(content) = operation
        .default_request_content()
        .filter(|_| sends_body(operation))
    {
        let _ = writeln!(
            out,
            "      contentType: {{ request: {} }},",
            quote(&content.content_type)
        );
    }
    let _ = writeln!(out, "      ...config,");
    let encoding = body_encoding(operation).filter(|_| sends_body(operation));
    if let Some(styles) = styles(&operation.parameters, encoding) {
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

fn encoding_entry(property: &str, encoding: &BodyEncoding) -> String {
    let parts: Vec<String> = [
        encoding
            .style
            .as_ref()
            .map(|style| format!("style: {}", quote(style))),
        encoding
            .explode
            .map(|explode| format!("explode: {explode}")),
        encoding
            .allow_reserved
            .map(|allow| format!("allowReserved: {allow}")),
        encoding
            .content_type
            .as_ref()
            .map(|content_type| format!("contentType: {}", quote(content_type))),
    ]
    .into_iter()
    .flatten()
    .collect();
    format!("{}: {{ {} }}", property_key(property), parts.join(", "))
}

fn styles(parameters: &[ParameterNode], encoding: Option<&MediaContent>) -> Option<String> {
    let groups = [
        ("path", ParameterLocation::Path),
        ("query", ParameterLocation::Query),
        ("header", ParameterLocation::Header),
        ("cookie", ParameterLocation::Cookie),
    ];
    let mut entries: Vec<String> = groups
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
    if let Some(encoding) = encoding {
        let items: Vec<String> = encoding
            .encoding
            .iter()
            .map(|(property, encoding)| encoding_entry(property, encoding))
            .collect();
        entries.push(format!(
            "body: {{ {}, ...config.styles?.body }}",
            items.join(", ")
        ));
    }
    (!entries.is_empty()).then(|| format!("{{ ...config.styles, {} }}", entries.join(", ")))
}
