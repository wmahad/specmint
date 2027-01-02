mod revive;
mod sdk;
mod streams;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::PathBuf;

use indexmap::IndexSet;
use schemars::JsonSchema;
use serde::Deserialize;

use specmint::adapter::{
    ApiKeyLocation, BodyEncoding, EnumValue, MediaContent, MediaType, OperationNode,
    ParameterLocation, ParameterNode, ParsedSpec, PrimitiveKind, SchemaMap, SchemaNode,
    SecurityScheme, SecuritySchemes, operation_location,
};
use specmint::barrel::BarrelFolder;
use specmint::config::{
    AffixNamingPatch, AffixNamingRule, CaseStyle, Config, OutputConfig, OverrideKind, PluginOutput,
};
use specmint::error::{Error, Result};
use specmint::naming::{
    AffixNames, AffixOverride, Declaration, Naming, Scope, Slot, apply_affix_rule_with_suffix,
    object_key, property_key, quote,
};
use specmint::plugin::{ActiveDependency, OutputFile, Plugin, PluginContext};
use specmint::write::{file_in, import_between, import_specifier, path_between};

use revive::{OperationReviver, REVIVERS_FILE, REVIVERS_IMPORT, Revivers};
use sdk::{RootMember, SdkClass, TagGroup, render_class, render_root, tag_groups};
pub use sdk::{SdkMode, SdkNaming, SdkOptions};
use specmint_plugin_ts::{
    LocalOperationTypes, OperationTypeNames, OperationTypes, TsOptions, blob_schema_names,
    recursive_read_only_types, shared_binary_types,
};
use specmint_plugin_zod::{
    OperationSchemaNames, StatusSchemas, ZodOptions, ZodPlugin, operation_schema_names,
};
use streams::{OperationStream, STREAMS_FILE, item_slot, stream_warning};
pub use streams::{streaming_media_type, success_codes};

pub struct ClientPlugin;

fn msw_takes_the_server(config: &Config) -> Result<bool> {
    #[derive(Deserialize)]
    struct MswBase {
        #[serde(rename = "baseURL")]
        base_url: Option<String>,
    }
    let msw = config.plugins.section::<MswBase>("msw")?;
    Ok(msw
        .and_then(|msw| msw.base_url)
        .is_none_or(|url| url == "*"))
}

const RUNTIME_DIR: &str = ".specmint";

const RUNTIME: [(&str, &str); 5] = [
    ("auth.ts", include_str!("../templates/auth.ts")),
    ("client.ts", include_str!("../templates/client.ts")),
    ("mediaTypes.ts", include_str!("../templates/mediaTypes.ts")),
    (
        "serializers.ts",
        include_str!("../templates/serializers.ts"),
    ),
    ("types.ts", include_str!("../templates/types.ts")),
];

const TRANSPORT_FILE: &str = "transport.ts";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ClientTransport {
    #[default]
    Fetch,
    Axios,
}

impl ClientTransport {
    fn template(self) -> &'static str {
        match self {
            Self::Fetch => include_str!("../templates/transport.ts"),
            Self::Axios => include_str!("../templates/axiosTransport.ts"),
        }
    }

    fn template_files(self, streaming: bool) -> impl Iterator<Item = (&'static str, &'static str)> {
        RUNTIME
            .into_iter()
            .chain([(TRANSPORT_FILE, self.template())])
            .chain(streaming.then_some((STREAMS_FILE, streams::STREAMS_TEMPLATE)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientRuntime<'a> {
    Bundled(ClientTransport),
    Custom(&'a str),
}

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

#[derive(Clone, Copy)]
enum Codec {
    Json,
    PlainText,
    Text,
    Binary,
    CatchAll,
}

impl Codec {
    fn value(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::PlainText => "plainText",
            Self::Text => "text",
            Self::Binary => "binary",
            Self::CatchAll => "catchAll",
        }
    }
}

const CODECS: [(&str, Codec); 13] = [
    ("application/json", Codec::Json),
    ("application/*+json", Codec::Json),
    ("text/json", Codec::Json),
    ("text/plain", Codec::PlainText),
    ("text/*", Codec::Text),
    ("application/xml", Codec::Text),
    ("application/*+xml", Codec::Text),
    ("application/octet-stream", Codec::Binary),
    ("application/pdf", Codec::Binary),
    ("image/*", Codec::Binary),
    ("audio/*", Codec::Binary),
    ("video/*", Codec::Binary),
    ("*/*", Codec::CatchAll),
];

const EXTENSION_PLACEHOLDER: &str = "{{ext}}";

const AXIOS_PLACEHOLDERS: [(&str, &str, &str); 4] = [
    ("{{rawStream}}", "", "data instanceof ReadableStream || "),
    (
        "{{streams}}",
        "",
        "    const streams = resolved.options?.responseType === 'stream';\n",
    ),
    (
        "{{responseType}}",
        "'arraybuffer'",
        "streams ? 'stream' : 'arraybuffer'",
    ),
    (
        "{{needsFetch}}",
        "body instanceof ReadableStream",
        "(streams || body instanceof ReadableStream)",
    ),
];

const BARREL_NAME: &str = "index";

const VALIDATION_ERROR: &str = "ValidationError";

fn barrel_runtime_exports(
    transport: ClientTransport,
    streaming: bool,
) -> impl Iterator<Item = &'static str> {
    transport
        .template_files(streaming)
        .filter(|(file, _)| {
            matches!(
                *file,
                "client.ts" | "types.ts" | TRANSPORT_FILE | STREAMS_FILE
            )
        })
        .flat_map(|(_, source)| source.lines())
        .filter_map(|line| line.strip_prefix("export "))
        .flat_map(exported_names)
}

fn reserved_names(options: &ClientOptions) -> Vec<&'static str> {
    match options.runtime() {
        ClientRuntime::Bundled(transport) => {
            barrel_runtime_exports(transport, options.streaming).collect()
        }
        ClientRuntime::Custom(_) => {
            let imports = options.runtime_imports();
            imports
                .types
                .into_iter()
                .chain(imports.values)
                .chain(options.validator.response.then_some(VALIDATION_ERROR))
                .collect()
        }
    }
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
    match words.find(|word| *word != "async") {
        Some("type" | "const" | "function" | "class") => words.next().into_iter().collect(),
        _ => Vec::new(),
    }
}

struct RuntimeImports {
    types: Vec<&'static str>,
    values: Vec<&'static str>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ClientReturnType {
    #[default]
    Full,
    Data,
    Plain,
}

impl ClientReturnType {
    pub fn client_call_is_async(self) -> bool {
        !matches!(self, Self::Data)
    }

    fn runtime_imports(self) -> RuntimeImports {
        let (types, values): (&[&str], &[&str]) = match self {
            Self::Full => (
                &["Options", "RequestResult", "Unwrappable"],
                &["client", "resolveThrowOnError", "withUnwrap"],
            ),
            Self::Data => (
                &["Options", "UnwrappedResult"],
                &["client", "resolveThrowOnError", "unwrapResult"],
            ),
            Self::Plain => (
                &["Options", "RequestResult"],
                &["client", "resolveThrowOnError"],
            ),
        };
        RuntimeImports {
            types: types.to_vec(),
            values: values.to_vec(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ClientOptions {
    #[serde(default = "default_output")]
    pub output: PluginOutput,
    #[serde(rename = "baseURL", default)]
    pub base_url: Option<String>,
    #[serde(default = "default_throw_on_error")]
    pub throw_on_error_default: bool,
    #[serde(default)]
    pub return_type: ClientReturnType,
    #[serde(default)]
    pub validator: ClientValidator,
    #[serde(default)]
    pub transport: Option<ClientTransport>,
    #[serde(default)]
    pub import_path: Option<String>,
    #[serde(default)]
    pub naming: AffixNamingPatch,
    #[serde(default)]
    pub overrides: Vec<AffixOverride>,
    #[serde(default)]
    pub sdk: Option<SdkOptions>,
    #[serde(default)]
    pub streaming: bool,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            output: default_output(),
            base_url: None,
            throw_on_error_default: true,
            return_type: ClientReturnType::Full,
            validator: ClientValidator::default(),
            transport: None,
            import_path: None,
            naming: AffixNamingPatch::default(),
            overrides: Vec::new(),
            sdk: None,
            streaming: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClientValidator {
    pub request: bool,
    pub params: bool,
    pub response: bool,
}

impl ClientValidator {
    pub fn is_on(self) -> bool {
        self.request || self.params || self.response
    }
}

const VALIDATOR_PARTS: [&str; 3] = ["request", "params", "response"];

fn validator_kind(value: &serde_json::Value, at: &str) -> std::result::Result<bool, String> {
    match value {
        serde_json::Value::String(name) if name == "zod" => Ok(true),
        serde_json::Value::Bool(false) => Ok(false),
        other => Err(format!("{at} is \"zod\" or false, got {other}")),
    }
}

impl<'de> Deserialize<'de> for ClientValidator {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        let parts = match &value {
            serde_json::Value::Object(parts) => parts,
            other => {
                let on = validator_kind(other, "validator").map_err(serde::de::Error::custom)?;
                return Ok(Self {
                    request: on,
                    params: on,
                    response: on,
                });
            }
        };
        if let Some(unknown) = parts
            .keys()
            .find(|key| !VALIDATOR_PARTS.contains(&key.as_str()))
        {
            return Err(serde::de::Error::custom(format!(
                "validator has no part `{unknown}`; the parts are request, params and response"
            )));
        }
        let part = |name: &str| {
            parts
                .get(name)
                .map_or(Ok(false), |value| {
                    validator_kind(value, &format!("validator.{name}"))
                })
                .map_err(serde::de::Error::custom)
        };
        Ok(Self {
            request: part("request")?,
            params: part("params")?,
            response: part("response")?,
        })
    }
}

impl JsonSchema for ClientValidator {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ClientValidator".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "anyOf": [
                { "enum": ["zod", false] },
                {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "request": { "enum": ["zod", false] },
                        "params": { "enum": ["zod", false] },
                        "response": { "enum": ["zod", false] }
                    }
                }
            ],
            "default": false
        })
    }
}

fn default_throw_on_error() -> bool {
    true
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

    pub fn declared(&self, naming: &Naming, index: usize, operation_id: &str) -> String {
        self.suffixed(operation_id, &naming.dedupe(&function_slot(index)))
    }

    fn suffixed(&self, operation_id: &str, dedupe: &str) -> String {
        apply_affix_rule_with_suffix(operation_id, dedupe, &self.0.rule_for(operation_id))
    }
}

pub fn function_slot(index: usize) -> Slot {
    Slot::operation(index, "client function")
}

fn generated_operations<'t, 'a>(
    operation_types: &'t OperationTypes<'a>,
) -> impl Iterator<Item = (usize, &'t OperationTypeNames<'a>)> {
    operation_types
        .iter()
        .enumerate()
        .filter(|(_, types)| !cannot_be_fetched(types.operation()))
}

fn file_types<'t>(types: &'t OperationTypeNames<'_>) -> Vec<(&'t str, Slot)> {
    let own = [types.options_name(), types.responses_name()]
        .map(|type_name| (type_name.name.as_str(), type_name.slot.clone()));
    let headers = types
        .operation()
        .responses
        .keys()
        .filter_map(|code| types.response_headers(code))
        .map(|name| (name, Slot::Reserved));
    own.into_iter().chain(headers).collect()
}

impl ClientOptions {
    pub fn from_config(config: &Config) -> Result<Self> {
        let options: Self = config.plugins.section_or_default(ClientPlugin.name())?;
        let names_a_file = options.output.path.ends_with(".ts")
            || options.sdk.is_some() && options.output.path.ends_with(".mts");
        if names_a_file && !options.writes_one_file() {
            let (holds, fix) = match &options.sdk {
                Some(_) => (
                    "class",
                    "; set plugins.client.sdk.mode to \"flat\" for one file",
                ),
                None => ("operation", ""),
            };
            return Err(Error::config(format!(
                "plugins.client.output.path is a directory, one file per {holds} goes in it, but it is `{}`{fix}",
                options.output.path
            )));
        }
        if let Some(import_path) = &options.import_path {
            if import_path.trim().is_empty() {
                return Err(Error::config(
                    "plugins.client.importPath is empty; name your client module, or leave importPath out to write the bundled runtime",
                ));
            }
            if options.transport.is_some() {
                return Err(Error::config(
                    "plugins.client.transport picks how the bundled runtime sends requests, and plugins.client.importPath replaces that runtime with your own; remove one of them",
                ));
            }
            if options.streaming {
                return Err(Error::config(
                    "plugins.client.streaming reads streams through the bundled runtime, which plugins.client.importPath replaces; remove one of them",
                ));
            }
            if options.base_url.is_some() {
                return Err(Error::config(
                    "plugins.client.baseURL is written into the bundled runtime, which plugins.client.importPath replaces; set the base URL in your client module instead",
                ));
            }
        }
        if let Some(sdk) = &options.sdk {
            let taken: Vec<&str> = reserved_names(&options)
                .into_iter()
                .chain(sdk::GLOBALS)
                .collect();
            sdk.check(&taken, !options.writes_one_file())?;
        }
        Ok(options)
    }

    fn writes_one_file(&self) -> bool {
        [".ts", ".mts"]
            .iter()
            .any(|ending| self.output.path.ends_with(ending))
            && self
                .sdk
                .as_ref()
                .is_some_and(|sdk| sdk.mode == SdkMode::Flat)
    }

    fn runtime_imports(&self) -> RuntimeImports {
        let mut imports = self.return_type.runtime_imports();
        if self.sdk.is_some() {
            imports.types.splice(0..0, sdk::CLASS_TYPES);
            imports.values[0] = sdk::CREATE_CLIENT;
        }
        imports
    }

    pub fn runtime(&self) -> ClientRuntime<'_> {
        match &self.import_path {
            Some(import_path) => ClientRuntime::Custom(import_path),
            None => ClientRuntime::Bundled(self.transport()),
        }
    }

    fn has_default_config(&self, spec: &ParsedSpec) -> bool {
        matches!(self.runtime(), ClientRuntime::Bundled(_))
            && (self.base_url.is_some() || spec.base_url.is_some())
    }

    fn transport(&self) -> ClientTransport {
        self.transport.unwrap_or_default()
    }

    pub fn runtime_import(&self, output: &OutputConfig, from: &str) -> String {
        match self.runtime() {
            ClientRuntime::Custom(import_path) => {
                let name = from.rsplit('/').next().unwrap_or(from);
                let in_client_folder = from == self.file(name);
                if in_client_folder || !is_relative(import_path) {
                    import_path.to_string()
                } else {
                    path_between(output, from, &self.file(import_path))
                }
            }
            ClientRuntime::Bundled(_) => import_between(output, from, &runtime_file("client.ts")),
        }
    }

    pub fn function_names(&self) -> Result<FunctionNames> {
        Ok(FunctionNames(AffixNames::new(
            default_naming().apply_patch(&self.naming),
            OverrideKind::OperationId,
            self.overrides.clone(),
            "plugins.client.overrides",
        )?))
    }

    pub fn file(&self, name: &str) -> String {
        if self.writes_one_file() {
            let folder = self.output.path.rsplit_once('/');
            return file_in(folder.map_or("", |(folder, _)| folder), name);
        }
        file_in(&self.output.path, name)
    }

    fn class_file(&self, class: &SdkClass) -> String {
        if self.writes_one_file() {
            self.output.path.clone()
        } else {
            self.file(&format!("{}.ts", class.stem))
        }
    }

    fn files<'t, 'a>(
        &self,
        naming: &Naming,
        schemas: &'a SchemaMap,
        operation_types: &'t OperationTypes<'a>,
    ) -> Result<Vec<ClientFile<'t, 'a>>> {
        let names = self.function_names()?;
        let operations =
            generated_operations(operation_types).map(|(index, types)| FileOperation {
                index,
                types,
                name: names.declared(naming, index, &types.operation().operation_id),
                stream: self
                    .streaming
                    .then(|| OperationStream::new(types.operation(), index, naming, schemas))
                    .flatten(),
            });
        let Some(sdk) = &self.sdk else {
            return Ok(operations
                .map(|operation| ClientFile {
                    path: self.file(&format!("{}.ts", operation.name)),
                    class: None,
                    operations: vec![operation],
                })
                .collect());
        };
        if let (SdkMode::Flat, Some(root)) = (sdk.mode, sdk.root()) {
            return Ok(vec![ClientFile {
                path: self.class_file(&root),
                class: Some(root),
                operations: operations.collect(),
            }]);
        }
        let tagged = operations.map(|operation| {
            let tag = operation.types.operation().tags.first();
            (operation, tag.map(String::as_str))
        });
        Ok(tag_groups(sdk, tagged)
            .into_iter()
            .map(|(group, operations)| {
                let class = group.class(sdk, naming);
                ClientFile {
                    path: self.class_file(&class),
                    class: Some(class),
                    operations,
                }
            })
            .collect())
    }

    fn sdk_root(&self, naming: &Naming, spec: &ParsedSpec) -> Option<SdkRoot> {
        let sdk = self.sdk.as_ref()?;
        if sdk.mode == SdkMode::Flat {
            return None;
        }
        let class = sdk.root()?;
        let members = sdk_groups(sdk, spec)
            .into_iter()
            .map(|(group, _)| {
                let slot = group.property_slot();
                SdkMember {
                    property: sdk.property(group.tag(), &naming.dedupe(&slot)),
                    slot,
                    class: group.class(sdk, naming),
                }
            })
            .collect();
        Some(SdkRoot {
            path: self.class_file(&class),
            class,
            members,
        })
    }
}

struct ClientFile<'t, 'a> {
    path: String,
    class: Option<SdkClass>,
    operations: Vec<FileOperation<'t, 'a>>,
}

struct FileOperation<'t, 'a> {
    index: usize,
    types: &'t OperationTypeNames<'a>,
    name: String,
    stream: Option<OperationStream<'a>>,
}

impl ClientFile<'_, '_> {
    fn types(&self) -> Vec<(&str, Slot)> {
        self.operations
            .iter()
            .flat_map(|operation| file_types(operation.types))
            .collect()
    }
}

struct SdkRoot {
    path: String,
    class: SdkClass,
    members: Vec<SdkMember>,
}

struct SdkMember {
    property: String,
    slot: Slot,
    class: SdkClass,
}

fn sdk_groups<'a>(
    sdk: &SdkOptions,
    spec: &'a ParsedSpec,
) -> Vec<(TagGroup<'a>, Vec<&'a OperationNode>)> {
    let operations = spec
        .operations
        .iter()
        .filter(|operation| !cannot_be_fetched(operation));
    tag_groups(
        sdk,
        operations.map(|operation| (operation, operation.tags.first().map(String::as_str))),
    )
}

fn is_relative(specifier: &str) -> bool {
    matches!(specifier, "." | "..") || specifier.starts_with("./") || specifier.starts_with("../")
}

fn runtime_file(name: &str) -> String {
    format!("{RUNTIME_DIR}/{name}")
}

pub fn cannot_be_fetched(operation: &OperationNode) -> bool {
    operation.method.eq_ignore_ascii_case("trace")
}

pub fn sends_body(operation: &OperationNode) -> bool {
    !operation.request_content.is_empty()
        && !["get", "head"]
            .iter()
            .any(|method| operation.method.eq_ignore_ascii_case(method))
}

fn is_form(media_type: &MediaType) -> bool {
    media_type.is_form_urlencoded() || media_type.is_multipart_form()
}

fn codec_of(media_type: &MediaType) -> Option<Codec> {
    let essence = media_type.essence();
    let (kind, subtype) = essence.split_once('/')?;
    let suffix = subtype
        .rsplit_once('+')
        .map(|(_, suffix)| format!("{kind}/*+{suffix}"));
    let json = media_type.is_json().then(|| "application/json".to_string());
    [Some(essence.to_string()), suffix, json]
        .into_iter()
        .flatten()
        .chain([format!("{kind}/*"), "*/*".to_string()])
        .find_map(|key| {
            CODECS
                .iter()
                .find(|(pattern, _)| *pattern == key)
                .map(|(_, codec)| *codec)
        })
}

fn resolve<'a>(schema: &'a SchemaNode, schemas: &'a SchemaMap) -> &'a SchemaNode {
    let mut current = schema;
    for _ in 0..schemas.len() {
        match current {
            SchemaNode::Ref { name } => match schemas.get(name) {
                Some(next) => current = next,
                None => break,
            },
            _ => break,
        }
    }
    current
}

fn is_text(schema: &SchemaNode, schemas: &SchemaMap) -> bool {
    match resolve(schema, schemas) {
        SchemaNode::Primitive { primitive, .. } => *primitive == PrimitiveKind::String,
        SchemaNode::Enum { values, .. } => values
            .iter()
            .all(|value| matches!(value, EnumValue::String(_) | EnumValue::Null)),
        _ => false,
    }
}

fn is_scalar(schema: &SchemaNode, schemas: &SchemaMap) -> bool {
    matches!(
        resolve(schema, schemas),
        SchemaNode::Primitive { .. } | SchemaNode::Enum { .. }
    )
}

fn has_encoder(content: &MediaContent, schemas: &SchemaMap) -> bool {
    let media_type = content.media_type();
    if is_form(&media_type) {
        return true;
    }
    let schema = content.schema.as_ref();
    let takes_encoded = match schema {
        Some(schema) => is_text(schema, schemas),
        None => media_type.is_binary() || media_type.essence().starts_with("text/"),
    };
    if media_type.essence().contains('*') {
        return takes_encoded;
    }
    match codec_of(&media_type) {
        Some(Codec::Json) => true,
        Some(Codec::PlainText) => schema.is_none_or(|schema| is_scalar(schema, schemas)),
        _ => takes_encoded,
    }
}

fn form_media_types(spec: &ParsedSpec) -> Vec<&'static FormMediaType> {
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
        &["ts", "zod"]
    }

    fn active_dependencies(&self, config: &Config) -> Result<Vec<ActiveDependency>> {
        let mut dependencies = vec![ActiveDependency {
            plugin: "ts",
            other_fix: None,
        }];
        if ClientOptions::from_config(config)?.validator.is_on() {
            dependencies.push(ActiveDependency {
                plugin: ZodPlugin.name(),
                other_fix: Some("set plugins.client.validator to false".to_string()),
            });
        }
        Ok(dependencies)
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
        let mut files: Vec<PathBuf> = match options.runtime() {
            ClientRuntime::Bundled(transport) => transport
                .template_files(options.streaming)
                .map(|(name, _)| PathBuf::from(runtime_file(name)))
                .chain([PathBuf::from(runtime_file("config.ts"))])
                .collect(),
            ClientRuntime::Custom(_) => Vec::new(),
        };
        if config.adapter.type_mapping().revives() {
            files.push(PathBuf::from(runtime_file(REVIVERS_FILE)));
        }
        if let Some(root) = options.sdk.as_ref().and_then(SdkOptions::root) {
            files.push(PathBuf::from(options.class_file(&root)));
        }
        Ok(files)
    }

    fn barrel_folder(&self, config: &Config) -> Result<Option<BarrelFolder>> {
        let options = ClientOptions::from_config(config)?;
        Ok(Some(BarrelFolder {
            internal: vec![RUNTIME_DIR.to_string()],
            public: match options.runtime() {
                ClientRuntime::Bundled(_) => ["client.ts"]
                    .into_iter()
                    .chain(options.streaming.then_some(STREAMS_FILE))
                    .map(runtime_file)
                    .collect(),
                ClientRuntime::Custom(_) => Vec::new(),
            },
            single_file: options.writes_one_file(),
            ..BarrelFolder::new(options.file(""))
        }))
    }

    fn declared_names(&self, ctx: &PluginContext<'_>) -> Result<Vec<Declaration>> {
        let options = ClientOptions::from_config(ctx.config)?;
        let in_folder = !options.writes_one_file();
        let barrel = Scope::File(options.file("index.ts"));
        let file_names = Scope::FileNames(options.file(""));
        let mut declarations = Vec::new();
        if in_folder {
            declarations.push(Declaration::new(
                file_names.clone(),
                BARREL_NAME,
                Slot::Reserved,
            ));
        }
        declarations.extend(
            reserved_names(&options)
                .into_iter()
                .map(|name| Declaration::new(barrel.clone(), name, Slot::Reserved)),
        );
        let ts = TsOptions::from_config(ctx.config)?;
        let operation_types = OperationTypes::new(ctx.naming, ctx.spec)
            .in_namespace(ts.type_namespace(|| Ok(Vec::new()))?);
        let validation = Validation::new(ctx, &options, &operation_types)?;
        let declare_class =
            |declarations: &mut Vec<Declaration>, class: &SdkClass, file: &Scope| {
                let slot = &class.slot;
                declarations.push(Declaration::new(barrel.clone(), &class.name, slot.clone()));
                declarations.push(Declaration::new(file.clone(), &class.name, slot.clone()));
                if in_folder {
                    declarations.push(Declaration::new(
                        file_names.clone(),
                        &class.stem,
                        slot.clone(),
                    ));
                }
            };
        if let Some(root) = options.sdk_root(ctx.naming, ctx.spec) {
            let file = Scope::File(root.path.clone());
            let members = Scope::Members(root.path);
            declare_class(&mut declarations, &root.class, &file);
            declarations.push(Declaration::new(
                members.clone(),
                sdk::MEMBERS[0],
                Slot::Reserved,
            ));
            for member in root.members {
                declarations.push(Declaration::new(
                    file.clone(),
                    member.class.name,
                    member.class.slot,
                ));
                declarations.push(Declaration::new(
                    members.clone(),
                    member.property,
                    member.slot,
                ));
            }
        }
        for client_file in options.files(ctx.naming, &ctx.spec.schemas, &operation_types)? {
            let file = Scope::File(client_file.path.clone());
            if let Some(class) = &client_file.class {
                declare_class(&mut declarations, class, &file);
                let members = Scope::Members(client_file.path.clone());
                let imports = options.runtime_imports();
                let own = imports.types.into_iter().chain(imports.values);
                declarations.extend(
                    own.chain(sdk::GLOBALS)
                        .chain(
                            options
                                .streaming
                                .then_some(streams::IMPORTS)
                                .into_iter()
                                .flatten(),
                        )
                        .chain([sdk::DEFAULT_CONFIG, VALIDATION_ERROR])
                        .map(|name| Declaration::new(file.clone(), name, Slot::Reserved)),
                );
                declarations.extend(
                    sdk::MEMBERS
                        .map(|name| Declaration::new(members.clone(), name, Slot::Reserved)),
                );
                for operation in &client_file.operations {
                    declarations.push(Declaration::new(
                        members.clone(),
                        &operation.name,
                        function_slot(operation.index),
                    ));
                }
            } else {
                for FileOperation { index, name, .. } in &client_file.operations {
                    let slot = function_slot(*index);
                    declarations.push(Declaration::new(barrel.clone(), name, slot.clone()));
                    declarations.push(Declaration::new(file_names.clone(), name, slot.clone()));
                    declarations.push(Declaration::new(file.clone(), name, slot));
                }
            }
            let used = client_file.types();
            let local = ts.local_operation_types(
                ctx.naming,
                ctx.spec,
                &operation_types,
                used.iter().map(|(name, _)| *name),
            )?;
            let declared = local
                .declared
                .iter()
                .map(|type_name| (type_name.name.clone(), type_name.slot.clone()));
            for (type_name, type_slot) in local.imports(used).chain(declared) {
                declarations.push(Declaration::new(file.clone(), type_name, type_slot));
            }
            if client_file.operations.iter().any(|op| op.stream.is_some()) {
                let imports = options.runtime_imports();
                declarations.extend(
                    imports
                        .types
                        .into_iter()
                        .chain(imports.values)
                        .chain(streams::IMPORTS)
                        .chain(sdk::GLOBALS)
                        .chain(["Unwrapped", VALIDATION_ERROR])
                        .map(|name| Declaration::new(file.clone(), name, Slot::Reserved)),
                );
            }
            let mut item_types: Vec<(String, Slot)> = Vec::new();
            for operation in &client_file.operations {
                let Some(stream) = &operation.stream else {
                    continue;
                };
                let slot = item_slot(operation.index);
                for scope in [&barrel, &file] {
                    declarations.push(Declaration::new(
                        scope.clone(),
                        &stream.item_name,
                        slot.clone(),
                    ));
                }
                if let Some(item) = stream.item {
                    let item =
                        ts.response_expression(ctx.naming, ctx.spec, &operation_types, item)?;
                    for import in item.imports {
                        if !item_types.contains(&import) {
                            item_types.push(import);
                        }
                    }
                }
            }
            declarations.extend(
                item_types
                    .into_iter()
                    .map(|(name, slot)| Declaration::new(file.clone(), name, slot)),
            );
            if let Some(validation) = &validation {
                let mut imports: IndexSet<String> = IndexSet::new();
                for operation in &client_file.operations {
                    imports.extend(validation.validators(operation).imports);
                }
                declarations.extend(
                    imports
                        .into_iter()
                        .map(|name| Declaration::new(file.clone(), name, Slot::Reserved)),
                );
            }
        }
        Ok(declarations)
    }

    fn warnings(&self, ctx: &PluginContext<'_>, selected: &[&str]) -> Result<Vec<String>> {
        let strip_readonly = TsOptions::from_config(ctx.config)?.strip_readonly;
        let options = ClientOptions::from_config(ctx.config)?;
        let runtime = options.runtime();
        let mut warnings: Vec<String> = ctx
            .spec
            .operations
            .iter()
            .filter(|operation| cannot_be_fetched(operation))
            .map(|operation| trace_warning(runtime, &operation.operation_id))
            .collect();
        if let (ClientRuntime::Custom(import_path), Some(server)) = (runtime, &ctx.spec.base_url)
            && !(selected.contains(&"msw") && msw_takes_the_server(ctx.config)?)
        {
            warnings.push(format!(
                "adapter.server picks {server}, which nothing uses, because plugins.client.importPath replaces the runtime it is written into; set the base URL in {import_path} instead"
            ));
        }
        if let Some(sdk) = options.sdk.as_ref().filter(|sdk| sdk.mode == SdkMode::Tag) {
            for (group, _) in sdk_groups(sdk, ctx.spec) {
                if let [first, rest @ ..] = group.tags.as_slice()
                    && !rest.is_empty()
                {
                    warnings.push(format!(
                        "the tags {first} and {} both name the class {}, so the client puts their operations in that one class",
                        rest.join(", "),
                        group.class(sdk, ctx.naming).name
                    ));
                }
            }
        }
        let mapping = ctx.config.adapter.type_mapping();
        if mapping.revives() {
            let revivers = Revivers::new(&ctx.spec.schemas, ctx.naming, mapping);
            for operation in &ctx.spec.operations {
                if cannot_be_fetched(operation) {
                    continue;
                }
                let stream = options
                    .streaming
                    .then(|| OperationStream::new(operation, 0, ctx.naming, &ctx.spec.schemas))
                    .flatten();
                revivers.operation_reviver(operation, "", stream.is_some());
                if let Some(item) = stream.and_then(|stream| stream.item) {
                    revivers.item_reviver(item, "", &operation.operation_id);
                }
            }
            revivers.render();
            warnings.extend(revivers.ambiguities());
        }
        let blobs = blob_schema_names(ctx.spec);
        let operations: Vec<&OperationNode> = ctx
            .spec
            .operations
            .iter()
            .filter(|operation| !cannot_be_fetched(operation))
            .collect();
        for operation in operations {
            let id = &operation.operation_id;
            warnings.extend(security_warnings(
                runtime,
                operation,
                &ctx.spec.security_schemes,
            ));
            if matches!(runtime, ClientRuntime::Custom(_)) {
                continue;
            }
            warnings.extend(slot_warnings(operation, &ctx.spec.security_schemes));
            warnings.extend(stream_warning(operation, options.streaming));
            if options.streaming
                && options.validator.response
                && let Some(stream) =
                    OperationStream::new(operation, 0, ctx.naming, &ctx.spec.schemas)
                && matches!(stream.item, Some(item) if !matches!(item, SchemaNode::Ref { .. }))
            {
                warnings.push(format!(
                    "the items {id} streams are not validated, since their schema is written inline; move it to components.schemas"
                ));
            }
            if operation.request_body.is_some() && !sends_body(operation) {
                warnings.push(format!(
                    "the client sends no body with a {} request, so the request body of {id} is not sent",
                    operation.method.to_ascii_uppercase()
                ));
            }
            if sends_body(operation) {
                warnings.extend(body_warnings(operation, &ctx.spec.schemas));
                warnings.extend(
                    shared_binary_types(operation, &ctx.spec.schemas, &blobs, strip_readonly)
                        .into_iter()
                        .map(|name| {
                            format!(
                                "the request body of {id} refers to {name}, which JSON also uses, so its binary properties are typed as string and a Blob or File passed for one needs a cast"
                            )
                        }),
                );
            }
            for parameter in &operation.parameters {
                let Some(content_type) = &parameter.content_type else {
                    continue;
                };
                let media_type = MediaType::parse(content_type);
                if !media_type.is_json() && media_type.essence() != "text/plain" {
                    warnings.push(format!(
                        "the client cannot encode {content_type}, so the {} parameter {} of {id} is sent by its style instead",
                        parameter.location.name(),
                        parameter.name,
                    ));
                }
            }
        }
        if options.validator.is_on() {
            warnings.extend(validation_warnings(
                ctx,
                options.validator,
                strip_readonly,
                &ZodOptions::from_config(ctx.config)?.output.path,
            ));
        }
        Ok(warnings)
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = ClientOptions::from_config(ctx.config)?;
        let output = &ctx.config.output;
        let mut files = match options.runtime() {
            ClientRuntime::Bundled(transport) => {
                runtime_files(output, &options, transport, ctx.spec)
            }
            ClientRuntime::Custom(_) => Vec::new(),
        };
        let mapping = ctx.config.adapter.type_mapping();
        let revivers = mapping
            .revives()
            .then(|| Revivers::new(&ctx.spec.schemas, ctx.naming, mapping));

        let ts = TsOptions::from_config(ctx.config)?;
        let ts_file = ts.output.path.clone();
        let operation_types = OperationTypes::new(ctx.naming, ctx.spec)
            .in_namespace(ts.type_namespace(|| self.declared_names(ctx))?);
        let validation = Validation::new(ctx, &options, &operation_types)?;
        for client_file in options.files(ctx.naming, &ctx.spec.schemas, &operation_types)? {
            let file = &client_file.path;
            let used = client_file.types();
            let items = client_file
                .operations
                .iter()
                .map(|operation| {
                    operation
                        .stream
                        .as_ref()
                        .and_then(|stream| stream.item)
                        .map(|item| {
                            ts.response_expression(ctx.naming, ctx.spec, &operation_types, item)
                        })
                        .transpose()
                })
                .collect::<Result<Vec<_>>>()?;
            let render = FileRender {
                streams_file: import_between(output, file, &runtime_file(STREAMS_FILE)),
                transport: options.transport(),
                item_imports: items
                    .iter()
                    .flatten()
                    .flat_map(|item| &item.imports)
                    .map(|(name, _)| name.clone())
                    .collect(),
                item_namespace: operation_types
                    .namespace()
                    .filter(|_| items.iter().flatten().any(|item| item.uses_namespace))
                    .map(str::to_string),
                runtime: options.runtime_import(output, file),
                imports: options.runtime_imports(),
                ts_file: import_between(output, file, &ts_file),
                zod_file: validation
                    .as_ref()
                    .map(|validation| import_between(output, file, &validation.file)),
                revivers_file: import_between(output, file, &runtime_file(REVIVERS_FILE)),
                config_file: (client_file.class.is_some()
                    && !client_file.operations.is_empty()
                    && options.has_default_config(ctx.spec))
                .then(|| import_between(output, file, &runtime_file("config.ts"))),
                return_type: options.return_type,
                throw_on_error_default: options.throw_on_error_default,
                schemes: &ctx.spec.security_schemes,
                local: ts.local_operation_types(
                    ctx.naming,
                    ctx.spec,
                    &operation_types,
                    used.iter().map(|(name, _)| *name),
                )?,
                used,
            };
            let operations: Vec<OperationRender<'_, '_>> = client_file
                .operations
                .iter()
                .zip(items)
                .map(|(operation, item)| OperationRender {
                    stream: operation.stream.as_ref().map(|stream| StreamRender {
                        stream,
                        item: item.map_or_else(|| "unknown".to_string(), |item| item.text),
                        revive: revivers.as_ref().and_then(|revivers| {
                            revivers.item_reviver(
                                stream.item?,
                                &format!("{REVIVERS_IMPORT}."),
                                &operation.types.operation().operation_id,
                            )
                        }),
                    }),
                    name: &operation.name,
                    types: operation.types,
                    revive: revivers.as_ref().and_then(|revivers| {
                        revivers.operation_reviver(
                            operation.types.operation(),
                            &format!("{REVIVERS_IMPORT}."),
                            operation.stream.is_some(),
                        )
                    }),
                    validators: validation
                        .as_ref()
                        .map(|validation| validation.validators(operation))
                        .filter(|validators| !validators.imports.is_empty()),
                })
                .collect();
            let contents = match &client_file.class {
                Some(class) => render.class(&class.name, &operations),
                None => render.functions(&operations),
            };
            files.push(OutputFile {
                relative_path: PathBuf::from(file),
                contents,
            });
        }
        if let Some(root) = options.sdk_root(ctx.naming, ctx.spec) {
            let members: Vec<RootMember> = root
                .members
                .into_iter()
                .map(|member| RootMember {
                    property: member.property,
                    module: import_between(output, &root.path, &options.class_file(&member.class)),
                    class: member.class.name,
                })
                .collect();
            files.push(OutputFile {
                contents: render_root(
                    &root.class.name,
                    &options.runtime_import(output, &root.path),
                    &members,
                ),
                relative_path: PathBuf::from(root.path),
            });
        }
        if let Some(revivers) = &revivers {
            files.push(OutputFile {
                relative_path: PathBuf::from(runtime_file(REVIVERS_FILE)),
                contents: revivers.render(),
            });
        }
        Ok(files)
    }
}

fn runtime_files(
    output: &OutputConfig,
    options: &ClientOptions,
    transport: ClientTransport,
    spec: &ParsedSpec,
) -> Vec<OutputFile> {
    let extension = output.extension.ts.as_str();
    let forms = form_media_types(spec);
    transport
        .template_files(options.streaming)
        .chain(forms.iter().map(|form| (form.module, form.source)))
        .map(|(name, source)| OutputFile {
            relative_path: PathBuf::from(runtime_file(name)),
            contents: AXIOS_PLACEHOLDERS.iter().fold(
                source.replace(EXTENSION_PLACEHOLDER, extension),
                |source, (placeholder, whole, streamed)| {
                    source.replace(
                        placeholder,
                        if options.streaming { streamed } else { whole },
                    )
                },
            ),
        })
        .chain([OutputFile {
            relative_path: PathBuf::from(runtime_file("config.ts")),
            contents: render_config(output, options, spec.base_url.as_deref(), &forms),
        }])
        .collect()
}

pub fn options_required(operation: &OperationNode) -> bool {
    operation.request_body_required && operation.request_body.is_some()
        || operation
            .parameters
            .iter()
            .any(|p| p.required && p.location != ParameterLocation::Cookie)
}

#[derive(Clone, Copy)]
enum Direction {
    Request,
    Response,
}

fn hidden_required(
    schema: &SchemaNode,
    schemas: &SchemaMap,
    direction: Direction,
    owner: &str,
    seen: &mut Vec<String>,
    found: &mut Vec<(String, String)>,
) {
    match schema {
        SchemaNode::Ref { name } => {
            if seen.contains(name) {
                return;
            }
            seen.push(name.clone());
            if let Some(target) = schemas.get(name) {
                hidden_required(target, schemas, direction, name, seen, found);
            }
        }
        SchemaNode::Object {
            properties,
            required,
            readonly_properties,
            writeonly_properties,
            additional_properties,
            ..
        } => {
            let hidden = match direction {
                Direction::Request => readonly_properties,
                Direction::Response => writeonly_properties,
            };
            for property in required.iter().filter(|name| hidden.contains(name)) {
                let entry = (owner.to_string(), property.clone());
                if !found.contains(&entry) {
                    found.push(entry);
                }
            }
            for child in properties.values().chain(additional_properties.as_deref()) {
                hidden_required(child, schemas, direction, owner, seen, found);
            }
        }
        SchemaNode::Array { items, .. } => {
            hidden_required(items, schemas, direction, owner, seen, found)
        }
        SchemaNode::AllOf { items, .. }
        | SchemaNode::OneOf { items, .. }
        | SchemaNode::AnyOf { items, .. } => {
            for item in items {
                hidden_required(item, schemas, direction, owner, seen, found);
            }
        }
        _ => {}
    }
}

fn validation_warnings(
    ctx: &PluginContext<'_>,
    validator: ClientValidator,
    strip_readonly: bool,
    zod_file: &str,
) -> Vec<String> {
    let schemas = &ctx.spec.schemas;
    let mut warnings: Vec<String> = Vec::new();
    let mut push = |warning: String| {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    };
    for operation in ctx
        .spec
        .operations
        .iter()
        .filter(|op| !cannot_be_fetched(op))
    {
        let id = &operation.operation_id;
        if validator.response {
            for schema in operation
                .response_content
                .values()
                .flatten()
                .filter_map(|content| content.schema.as_ref())
            {
                let mut found = Vec::new();
                hidden_required(
                    &schema.without_write_only(),
                    schemas,
                    Direction::Response,
                    "an inline schema",
                    &mut Vec::new(),
                    &mut found,
                );
                for (owner, property) in found {
                    push(format!(
                        "{owner} requires its writeOnly property {property}, which a response leaves out, so the client rejects a valid response of {id} when it validates it through {zod_file}"
                    ));
                }
            }
        }
        if validator.request && strip_readonly && sends_body(operation) {
            for name in recursive_read_only_types(operation, schemas) {
                let mut found = Vec::new();
                hidden_required(
                    &SchemaNode::Ref { name: name.clone() },
                    schemas,
                    Direction::Request,
                    &name,
                    &mut Vec::new(),
                    &mut found,
                );
                for (owner, property) in found {
                    push(format!(
                        "{owner} requires its readOnly property {property}, and the request body of {id} is recursive through {name}, so the client rejects a valid nested value when it validates it through {zod_file}"
                    ));
                }
            }
        }
        if validator.request && !strip_readonly && sends_body(operation) {
            for schema in operation
                .request_content
                .iter()
                .filter_map(|content| content.schema.as_ref())
            {
                let mut found = Vec::new();
                hidden_required(
                    schema,
                    schemas,
                    Direction::Request,
                    "the request body",
                    &mut Vec::new(),
                    &mut found,
                );
                for (owner, property) in found {
                    push(format!(
                        "{owner} requires its readOnly property {property}, which a request leaves out, so the client rejects a valid request body of {id} when it validates it through {zod_file}; set ts.stripReadonly to drop read-only properties from request bodies"
                    ));
                }
            }
        }
    }
    warnings
}

fn template_literal_body(source: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        if depth > 0 {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            out.push(c);
        } else if c == '$' && chars.peek() == Some(&'{') {
            chars.next();
            depth = 1;
            out.push_str("${");
        } else if matches!(c, '\\' | '`') {
            out.push('\\');
            out.push(c);
        } else {
            out.push(c);
        }
    }
    out
}

fn base_url_literal(base_url: &str) -> String {
    let is_expression = base_url
        .split_once("${")
        .is_some_and(|(_, rest)| rest.contains('}'));
    if is_expression {
        format!("`{}`", template_literal_body(base_url))
    } else {
        quote(base_url)
    }
}

fn render_config(
    output: &OutputConfig,
    options: &ClientOptions,
    server: Option<&str>,
    forms: &[&FormMediaType],
) -> String {
    let mut imports = format!(
        "import type {{ MediaTypes }} from {};\nimport type {{ ClientConfig }} from {};\n",
        quote(&import_specifier(output, "./mediaTypes.ts")),
        quote(&import_specifier(output, "./types.ts"))
    );
    let mut codecs: Vec<&str> = CODECS.iter().map(|(_, codec)| codec.value()).collect();
    codecs.sort_unstable();
    codecs.dedup();
    let _ = writeln!(
        imports,
        "import {{ {} }} from {};",
        codecs.join(", "),
        quote(&import_specifier(output, "./mediaTypes.ts"))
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
    let table: String = CODECS
        .iter()
        .map(|(pattern, codec)| (*pattern, codec.value()))
        .chain(forms.iter().map(|form| (form.content_type, form.value)))
        .map(|(pattern, value)| format!("  {}: {value},\n", quote(pattern)))
        .collect();
    let body = match (&options.base_url, server) {
        (Some(base_url), _) => format!("{{\n  baseURL: {},\n}}", base_url_literal(base_url)),
        (None, Some(server)) => format!("{{\n  baseURL: {},\n}}", quote(server)),
        (None, None) => "{}".to_string(),
    };
    format!(
        "{imports}\nexport const defaultMediaTypes: MediaTypes = {{\n{table}}};\n\nexport const defaultConfig: ClientConfig = {body};\n"
    )
}

fn form_contents(operation: &OperationNode) -> impl Iterator<Item = &MediaContent> {
    operation
        .request_content
        .iter()
        .filter(|content| is_form(&content.media_type()))
}

fn property_schema<'a>(
    schema: &'a SchemaNode,
    property: &str,
    schemas: &'a SchemaMap,
) -> Option<&'a SchemaNode> {
    match resolve(schema, schemas) {
        SchemaNode::Object { properties, .. } => properties.get(property),
        SchemaNode::AllOf { items, .. } => items
            .iter()
            .find_map(|item| property_schema(item, property, schemas)),
        _ => None,
    }
}

fn part_is_encodable(content_type: &str, schema: &SchemaNode, schemas: &SchemaMap) -> bool {
    let schema = match resolve(schema, schemas) {
        SchemaNode::Array { items, .. } => items,
        other => other,
    };
    if is_text(schema, schemas) {
        return true;
    }
    let types: Vec<MediaType> = content_type.split(',').map(MediaType::parse).collect();
    types.iter().any(MediaType::is_json)
        || matches!(types.as_slice(), [only] if only.essence() == "text/plain")
            && is_scalar(schema, schemas)
}

fn part_warnings(operation: &OperationNode, schemas: &SchemaMap) -> Vec<String> {
    let id = &operation.operation_id;
    let mut warnings = Vec::new();
    for content in form_contents(operation) {
        let media_type = content.media_type();
        for (property, encoding) in &content.encoding {
            let styled = media_type.is_form_urlencoded()
                && (encoding.style.is_some()
                    || encoding.explode.is_some()
                    || encoding.allow_reserved.is_some());
            let schema = content
                .schema
                .as_ref()
                .and_then(|schema| property_schema(schema, property, schemas));
            if let (false, Some(content_type), Some(schema)) =
                (styled, &encoding.content_type, schema)
                && !part_is_encodable(content_type, schema, schemas)
            {
                warnings.push(format!(
                    "the client cannot encode {content_type}, so {id} takes the {property} part of its {} body only already encoded, or with mediaTypes['{}'].encode set",
                    media_type.essence(),
                    MediaType::parse(content_type).essence()
                ));
            }
            if media_type.is_multipart_form() && !encoding.headers.is_empty() {
                let (noun, verb) = if encoding.headers.len() == 1 {
                    ("header", "is")
                } else {
                    ("headers", "are")
                };
                warnings.push(format!(
                    "the client cannot set headers on a multipart part, so the {} {noun} of the {property} part of {id} {verb} not sent",
                    encoding.headers.join(", ")
                ));
            }
        }
    }
    warnings
}

fn body_warnings(operation: &OperationNode, schemas: &SchemaMap) -> Vec<String> {
    let id = &operation.operation_id;
    let mut warnings: Vec<String> = operation
        .request_content
        .iter()
        .filter(|content| !has_encoder(content, schemas))
        .map(|content| {
            let essence = content.media_type().essence().to_string();
            if essence.contains('*') {
                format!(
                    "{} is not a media type the client can send, so {id} sends that body only when it is already encoded, such as a string or Blob, and structured values need a concrete contentType",
                    content.content_type
                )
            } else {
                format!(
                    "the client has no encoder for {}, so {id} sends that body only when it is already encoded, such as a string or Blob, or when mediaTypes['{essence}'].encode is set",
                    content.content_type
                )
            }
        })
        .collect();
    warnings.extend(part_warnings(operation, schemas));
    warnings
}

fn api_key_location(location: ApiKeyLocation) -> &'static str {
    match location {
        ApiKeyLocation::Header => "header",
        ApiKeyLocation::Query => "query",
        ApiKeyLocation::Cookie => "cookie",
    }
}

fn scheme_literal(id: &str, scheme: &SecurityScheme, scopes: &[String]) -> Option<String> {
    let (kind, details) = match scheme {
        SecurityScheme::ApiKey { name, location } => (
            "apiKey",
            format!(
                "name: {}, in: {}",
                quote(name),
                quote(api_key_location(*location))
            ),
        ),
        SecurityScheme::Http { scheme } => ("http", format!("scheme: {}", quote(scheme))),
        SecurityScheme::OAuth2 { flows } => {
            let flows: Vec<String> = flows
                .iter()
                .map(|(flow, urls)| {
                    let urls: Vec<String> = [
                        ("authorizationUrl", &urls.authorization_url),
                        ("tokenUrl", &urls.token_url),
                        ("refreshUrl", &urls.refresh_url),
                    ]
                    .into_iter()
                    .filter_map(|(key, url)| {
                        url.as_ref().map(|url| format!("{key}: {}", quote(url)))
                    })
                    .collect();
                    format!("{}: {{ {} }}", property_key(flow), urls.join(", "))
                })
                .collect();
            ("oauth2", format!("flows: {{ {} }}", flows.join(", ")))
        }
        SecurityScheme::OpenIdConnect { url } => ("openIdConnect", format!("url: {}", quote(url))),
        SecurityScheme::MutualTls => return None,
    };
    let mut parts = vec![
        format!("type: {}", quote(kind)),
        format!("id: {}", quote(id)),
    ];
    if !scopes.is_empty() {
        let scopes: Vec<String> = scopes.iter().map(|scope| quote(scope)).collect();
        parts.push(format!("scopes: [{}]", scopes.join(", ")));
    }
    parts.push(details);
    Some(format!("{{ {} }}", parts.join(", ")))
}

fn security_literal(operation: &OperationNode, schemes: &SecuritySchemes) -> Option<String> {
    let requirements: Vec<String> = operation
        .security
        .iter()
        .filter(|requirement| requirement.keys().all(|id| schemes.contains_key(id)))
        .filter_map(|requirement| {
            let entries: Vec<String> = requirement
                .iter()
                .filter_map(|(id, scopes)| scheme_literal(id, &schemes[id], scopes))
                .collect();
            (!entries.is_empty()).then(|| format!("[{}]", entries.join(", ")))
        })
        .collect();
    (!requirements.is_empty()).then(|| format!("[{}]", requirements.join(", ")))
}

fn trace_warning(runtime: ClientRuntime<'_>, id: &str) -> String {
    match runtime {
        ClientRuntime::Bundled(ClientTransport::Fetch) => {
            format!("fetch cannot send a TRACE request, so the client writes no function for {id}")
        }
        ClientRuntime::Bundled(ClientTransport::Axios) => {
            format!("a web Request cannot carry TRACE, so the client writes no function for {id}")
        }
        ClientRuntime::Custom(_) => {
            format!("the client writes no function for the TRACE operation {id}")
        }
    }
}

fn mutual_tls_warning(runtime: ClientRuntime<'_>, name: &str, id: &str) -> String {
    match runtime {
        ClientRuntime::Bundled(ClientTransport::Fetch) => format!(
            "fetch cannot present a client certificate, so the transport must supply the mutualTLS scheme {name} of {id}"
        ),
        ClientRuntime::Bundled(ClientTransport::Axios) => format!(
            "axios presents a client certificate only through an httpsAgent in options, so the transport must supply the mutualTLS scheme {name} of {id}"
        ),
        ClientRuntime::Custom(_) => format!(
            "the generated functions pass no mutualTLS scheme, so your client must supply the mutualTLS scheme {name} of {id}"
        ),
    }
}

fn security_warnings(
    runtime: ClientRuntime<'_>,
    operation: &OperationNode,
    schemes: &SecuritySchemes,
) -> Vec<String> {
    let id = &operation.operation_id;
    let mut warnings = Vec::new();
    for name in operation
        .security
        .iter()
        .flat_map(|requirement| requirement.keys())
    {
        if !matches!(schemes.get(name), Some(SecurityScheme::MutualTls)) {
            continue;
        }
        let warning = mutual_tls_warning(runtime, name, id);
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    warnings
}

fn credential_slot(scheme: &SecurityScheme) -> Option<(String, String)> {
    let header = |name: &str| {
        let name = name.to_ascii_lowercase();
        (format!("header:{name}"), format!("{name} header"))
    };
    match scheme {
        SecurityScheme::ApiKey { name, location } => Some(match location {
            ApiKeyLocation::Header => header(name),
            ApiKeyLocation::Query => (format!("query:{name}"), format!("{name} query parameter")),
            ApiKeyLocation::Cookie => (format!("cookie:{name}"), format!("{name} cookie")),
        }),
        SecurityScheme::Http { .. }
        | SecurityScheme::OAuth2 { .. }
        | SecurityScheme::OpenIdConnect { .. } => Some(header("authorization")),
        SecurityScheme::MutualTls => None,
    }
}

fn slot_warnings(operation: &OperationNode, schemes: &SecuritySchemes) -> Vec<String> {
    let id = &operation.operation_id;
    let location = operation_location(&operation.path, &operation.method);
    let mut warnings = Vec::new();
    for requirement in &operation.security {
        if !requirement.keys().all(|name| schemes.contains_key(name)) {
            continue;
        }
        let mut taken: Vec<(String, &str)> = Vec::new();
        for name in requirement.keys() {
            let Some((slot, shown)) = credential_slot(&schemes[name]) else {
                continue;
            };
            let Some((_, first)) = taken.iter().find(|(other, _)| *other == slot) else {
                taken.push((slot, name));
                continue;
            };
            let warning = format!(
                "{id} requires the security schemes {first} and {name} together, but both go in the {shown}, so the client sends only {first} there (at {location})"
            );
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
    }
    warnings
}

pub fn result_type_arguments(
    types: &OperationTypeNames<'_>,
    throw_on_error: &str,
    checks_responses: bool,
) -> String {
    let headers: Vec<String> = types
        .operation()
        .responses
        .keys()
        .filter_map(|code| {
            Some(format!(
                "{}: {}",
                property_key(&code.to_ascii_lowercase()),
                types.response_headers(code)?
            ))
        })
        .collect();
    let mut arguments = format!("{}, {throw_on_error}", types.responses());
    if !headers.is_empty() {
        let _ = write!(arguments, ", {{ {} }}", headers.join("; "));
    } else if checks_responses {
        arguments.push_str(", Record<never, never>");
    }
    if checks_responses {
        let _ = write!(arguments, ", {VALIDATION_ERROR}");
    }
    arguments
}

struct Variant {
    return_type: String,
    opening: String,
    indent: &'static str,
    throw_on_error: String,
    closing: &'static str,
}

struct FileRender<'a> {
    runtime: String,
    imports: RuntimeImports,
    ts_file: String,
    zod_file: Option<String>,
    revivers_file: String,
    config_file: Option<String>,
    return_type: ClientReturnType,
    throw_on_error_default: bool,
    schemes: &'a SecuritySchemes,
    local: LocalOperationTypes,
    streams_file: String,
    transport: ClientTransport,
    item_imports: Vec<String>,
    item_namespace: Option<String>,
    used: Vec<(&'a str, Slot)>,
}

struct OperationRender<'r, 'a> {
    name: &'r str,
    types: &'r OperationTypeNames<'a>,
    revive: Option<OperationReviver>,
    validators: Option<Validators>,
    stream: Option<StreamRender<'r, 'a>>,
}

struct StreamRender<'r, 'a> {
    stream: &'r OperationStream<'a>,
    item: String,
    revive: Option<OperationReviver>,
}

#[derive(Default)]
struct Validators {
    entries: Vec<String>,
    imports: Vec<String>,
    responses: bool,
    item: Option<String>,
}

struct Validation<'a> {
    validator: ClientValidator,
    file: String,
    names: Vec<OperationSchemaNames>,
    items: Vec<Option<String>>,
    operations: Vec<&'a OperationNode>,
}

impl<'a> Validation<'a> {
    fn new(
        ctx: &PluginContext<'_>,
        options: &ClientOptions,
        operation_types: &OperationTypes<'a>,
    ) -> Result<Option<Self>> {
        if !options.validator.is_on() {
            return Ok(None);
        }
        let zod = ZodOptions::from_config(ctx.config)?;
        Ok(Some(Self {
            validator: options.validator,
            names: operation_schema_names(ctx.naming, ctx.spec, &zod, operation_types),
            items: operation_types
                .iter()
                .enumerate()
                .map(|(index, types)| {
                    let schemas = &ctx.spec.schemas;
                    let stream =
                        OperationStream::new(types.operation(), index, ctx.naming, schemas)?;
                    match stream.item? {
                        SchemaNode::Ref { name } => Some(zod.schema_name_for(ctx.naming, name)),
                        _ => None,
                    }
                })
                .collect(),
            file: zod.output.path,
            operations: operation_types
                .iter()
                .map(|types| types.operation())
                .collect(),
        }))
    }

    fn validators(&self, file_operation: &FileOperation<'_, '_>) -> Validators {
        let index = file_operation.index;
        let streams = file_operation.stream.is_some();
        let names = &self.names[index];
        let operation = self.operations[index];
        let mut validators = Validators::default();
        let import = |name: &str, validators: &mut Validators| {
            if !validators.imports.iter().any(|seen| seen == name) {
                validators.imports.push(name.to_string());
            }
            name.to_string()
        };
        if self.validator.request && sends_body(operation) {
            let body = if names.body_variants.is_empty() {
                names
                    .body
                    .as_deref()
                    .map(|name| import(name, &mut validators))
            } else {
                let entries: Vec<String> = names
                    .body_variants
                    .iter()
                    .map(|(content_type, name)| {
                        format!("{}: {}", quote(content_type), import(name, &mut validators))
                    })
                    .collect();
                Some(format!("{{ {} }}", entries.join(", ")))
            };
            if let Some(body) = body {
                validators.entries.push(format!("body: {body}"));
                if operation.request_body_required {
                    validators.entries.push("bodyRequired: true".to_string());
                }
            }
        }
        if self.validator.params {
            for (location, name) in &names.params {
                let key = location.options_key();
                let name = import(name, &mut validators);
                validators.entries.push(format!("{key}: {name}"));
            }
        }
        if streams && self.validator.response {
            validators.item = self.items[index]
                .as_deref()
                .map(|name| import(name, &mut validators));
        }
        let success = success_codes(&operation.responses);
        let statuses: Vec<_> = names
            .statuses
            .iter()
            .filter(|(code, _)| !streams || !success.contains(&code))
            .collect();
        if self.validator.response && !statuses.is_empty() {
            let unchecked = streams.then(|| format!("'2xx': {}", streams::UNCHECKED_BODY));
            let entries: Vec<String> = statuses
                .into_iter()
                .map(|(code, schemas)| {
                    let schema = match schemas {
                        StatusSchemas::Any(name) => import(name, &mut validators),
                        StatusSchemas::ByContentType(by_type) => {
                            let entries: Vec<String> = by_type
                                .iter()
                                .map(|(content_type, name)| {
                                    format!(
                                        "{}: {}",
                                        quote(content_type),
                                        import(name, &mut validators)
                                    )
                                })
                                .collect();
                            format!("{{ {} }}", entries.join(", "))
                        }
                    };
                    format!("{}: {schema}", quote(&code.to_ascii_lowercase()))
                })
                .chain(unchecked)
                .collect();
            validators
                .entries
                .push(format!("responses: {{ {} }}", entries.join(", ")));
            validators.responses = true;
        }
        validators.imports.sort();
        validators
    }
}

impl FileRender<'_> {
    fn functions(&self, operations: &[OperationRender<'_, '_>]) -> String {
        let mut out = self.header(operations);
        for operation in operations {
            out.push_str("export function ");
            out.push_str(&render_call(self, operation, "client"));
        }
        out
    }

    fn class(&self, name: &str, operations: &[OperationRender<'_, '_>]) -> String {
        if operations.is_empty() {
            return format!(
                "import type {{ {} }} from {};\n\n{}",
                sdk::CLASS_TYPES[0],
                quote(&self.runtime),
                render_class(name, false, &[])
            );
        }
        let methods: Vec<String> = operations
            .iter()
            .map(|operation| render_call(self, operation, "this.client"))
            .collect();
        format!(
            "{}{}",
            self.header(operations),
            render_class(name, self.config_file.is_some(), &methods)
        )
    }

    fn header(&self, operations: &[OperationRender<'_, '_>]) -> String {
        let mut out = String::new();
        let validators = || operations.iter().filter_map(|op| op.validators.as_ref());
        let mut runtime_types = self.runtime_types(operations);
        if validators().any(|validators| validators.responses) {
            runtime_types.push(VALIDATION_ERROR);
        }
        let mut import = |names: &str, from: &str| {
            let _ = writeln!(out, "import {names} from {};", quote(from));
        };
        import(
            &format!("type {{ {} }}", runtime_types.join(", ")),
            &self.runtime,
        );
        let type_imports: IndexSet<String> = self
            .local
            .imports(self.used.iter().cloned())
            .map(|(name, _)| name)
            .chain(self.item_imports.iter().cloned())
            .collect();
        if !type_imports.is_empty() {
            let names = Vec::from_iter(type_imports).join(", ");
            import(&format!("type {{ {names} }}"), &self.ts_file);
        }
        let namespace = self.local.namespace(self.used.iter().cloned());
        if let Some(namespace) = namespace.or(self.item_namespace.as_deref()) {
            import(&format!("type * as {namespace}"), &self.ts_file);
        }
        let mut schemas: Vec<&str> = validators()
            .flat_map(|validators| &validators.imports)
            .map(String::as_str)
            .collect();
        schemas.sort_unstable();
        schemas.dedup();
        if let (false, Some(zod_file)) = (schemas.is_empty(), &self.zod_file) {
            import(&format!("{{ {} }}", schemas.join(", ")), zod_file);
        }
        import(
            &format!("{{ {} }}", self.imports.values.join(", ")),
            &self.runtime,
        );
        let (stream_types, stream_values) = stream_imports(operations);
        if !stream_values.is_empty() {
            let types = Vec::from_iter(stream_types).join(", ");
            import(&format!("type {{ {types} }}"), &self.streams_file);
            let values = Vec::from_iter(stream_values).join(", ");
            import(&format!("{{ {values} }}"), &self.streams_file);
        }
        if let Some(config_file) = &self.config_file {
            import(&format!("{{ {} }}", sdk::DEFAULT_CONFIG), config_file);
        }
        let revives = |operation: &OperationRender<'_, '_>| {
            operation.revive.is_some()
                || operation
                    .stream
                    .as_ref()
                    .is_some_and(|stream| stream.revive.is_some())
        };
        if operations.iter().any(revives) {
            import(&format!("* as {REVIVERS_IMPORT}"), &self.revivers_file);
        }
        out.push('\n');
        out.push_str(&self.local.source);
        for StreamRender { stream, item, .. } in
            operations.iter().filter_map(|op| op.stream.as_ref())
        {
            let _ = writeln!(
                out,
                "export type {} = {};\n",
                stream.item_name,
                stream.item_type(item)
            );
        }
        out
    }

    fn runtime_types(&self, operations: &[OperationRender<'_, '_>]) -> Vec<&'static str> {
        let mut types = self.imports.types.clone();
        if operations
            .iter()
            .all(|operation| operation.stream.is_some())
        {
            let takes_options = operations
                .iter()
                .filter_map(|operation| operation.stream.as_ref())
                .any(|stream| stream.stream.is_json_lines());
            types.retain(|name| match *name {
                "Options" => takes_options,
                "RequestResult" | "UnwrappedResult" => false,
                _ => true,
            });
        }
        if self.return_type == ClientReturnType::Data
            && operations
                .iter()
                .any(|operation| operation.stream.is_some())
        {
            types.push("Unwrapped");
        }
        types
    }
}

fn stream_imports(
    operations: &[OperationRender<'_, '_>],
) -> (BTreeSet<&'static str>, BTreeSet<&'static str>) {
    let mut types = BTreeSet::new();
    let mut values = BTreeSet::new();
    for operation in operations {
        let Some(StreamRender { stream, .. }) = &operation.stream else {
            continue;
        };
        types.insert("StreamResult");
        types.extend(stream.item_import());
        if !stream.is_json_lines() {
            types.insert("StreamOptions");
        }
        values.extend(["streamMediaTypes", "toStream"]);
        if operation
            .validators
            .as_ref()
            .is_some_and(|validators| validators.responses)
        {
            values.insert(streams::UNCHECKED_BODY);
        }
    }
    (types, values)
}

fn render_call(
    render: &FileRender<'_>,
    rendered: &OperationRender<'_, '_>,
    default_client: &str,
) -> String {
    let types = rendered.types;
    let operation = types.operation();
    let options_type = types.options();
    let name = rendered.name;
    let fallback = render.throw_on_error_default;
    let default = if options_required(operation) {
        ""
    } else {
        " = {}"
    };
    let validators = rendered.validators.as_ref();
    let stream = rendered.stream.as_ref();
    let checks_responses = validators.is_some_and(|validators| validators.responses);
    let type_arguments = result_type_arguments(types, "ThrowOnError", checks_responses);
    let result = match stream {
        Some(StreamRender { stream, .. }) => {
            format!("StreamResult<{}, {type_arguments}>", stream.item_name)
        }
        None => format!("RequestResult<{type_arguments}>"),
    };
    let call = format!("apiClient<{type_arguments}>({{");
    let throw_on_error = format!("resolveThrowOnError(config.throwOnError, {fallback})");
    let variant = match render.return_type {
        ClientReturnType::Full => Variant {
            return_type: format!("Unwrappable<{result}>"),
            opening: format!("\n  return withUnwrap<{result}>(\n    {call}\n"),
            indent: "    ",
            throw_on_error: format!("throwOnError: {throw_on_error}"),
            closing: "    }),\n  );\n",
        },
        ClientReturnType::Data => Variant {
            return_type: match stream {
                Some(_) => format!("Promise<Unwrapped<{result}, ThrowOnError>>"),
                None => format!("Promise<UnwrappedResult<{type_arguments}>>"),
            },
            opening: format!(
                "  const throwOnError = {throw_on_error};\n\n  return unwrapResult(\n    {call}\n"
            ),
            indent: "    ",
            throw_on_error: "throwOnError".to_string(),
            closing: "    }),\n    throwOnError,\n  );\n",
        },
        ClientReturnType::Plain => Variant {
            return_type: format!("Promise<{result}>"),
            opening: format!("\n  return {call}\n"),
            indent: "  ",
            throw_on_error: format!("throwOnError: {throw_on_error}"),
            closing: "  });\n",
        },
    };

    let reads_events = stream.is_some_and(|stream| !stream.stream.is_json_lines());
    let mut out = String::new();
    let _ = writeln!(out, "{name}<ThrowOnError extends boolean = {fallback}>(");
    let _ = writeln!(
        out,
        "  options: {}<{options_type}, ThrowOnError>{default},",
        if reads_events {
            "StreamOptions"
        } else {
            "Options"
        }
    );
    let _ = writeln!(out, "): {} {{", variant.return_type);
    let _ = writeln!(
        out,
        "  const {{ client: apiClient = {default_client}, {}...config }} = options;",
        if reads_events { "terminator, " } else { "" }
    );
    match stream {
        Some(StreamRender { stream, .. }) => {
            let wrapped = format!(
                "toStream<{}, {type_arguments}>(\n{}  {call}",
                stream.item_name, variant.indent
            );
            out.push_str(&variant.opening.replacen(&call, &wrapped, 1));
        }
        None => out.push_str(&variant.opening),
    }
    let mut fields = vec![
        format!("method: {}", quote(&operation.method.to_ascii_uppercase())),
        format!("url: {}", quote(&operation.code_path())),
    ];
    if let Some(server) = operation.servers.first() {
        fields.push(format!("serverURL: {}", quote(server)));
    }
    fields.push("...config".to_string());
    if let Some(security) = security_literal(operation, render.schemes) {
        fields.push(format!("security: config.security ?? {security}"));
    }
    if let Some(content) = operation
        .default_request_content()
        .filter(|_| sends_body(operation))
    {
        fields.push(format!(
            "contentType: config.contentType ?? {{ request: {} }}",
            quote(&content.content_type)
        ));
    }
    let encodings = if sends_body(operation) {
        encodings(operation)
    } else {
        Vec::new()
    };
    if let Some(styles) = styles(&operation.parameters, &encodings) {
        fields.push(format!("styles: {styles}"));
    }
    if let Some(revive) = &rendered.revive {
        fields.push(format!("revive: {}", revive.reviver));
        if revive.exact {
            fields.push(format!("parseJson: {REVIVERS_IMPORT}.parseExact"));
        }
    }
    if let Some(validators) = validators.filter(|validators| !validators.entries.is_empty()) {
        fields.push(format!(
            "validators: {{ {}, ...config.validators }}",
            validators.entries.join(", ")
        ));
    }
    let Some(StreamRender { stream, revive, .. }) = stream else {
        fields.push(variant.throw_on_error);
        for field in fields {
            let _ = writeln!(out, "{}  {field},", variant.indent);
        }
        out.push_str(variant.closing);
        let _ = writeln!(out, "}}");
        return out;
    };
    fields.push("mediaTypes: { ...config.mediaTypes, ...streamMediaTypes }".to_string());
    if render.transport == ClientTransport::Axios {
        fields.push("options: { responseType: 'stream', ...config.options }".to_string());
    }
    fields.push(variant.throw_on_error);
    let indent = variant.indent;
    for field in fields {
        let _ = writeln!(out, "{indent}    {field},");
    }
    let mut settings = stream.settings();
    if let Some(revive) = revive {
        if revive.exact {
            settings.push(format!("parseJson: {REVIVERS_IMPORT}.parseExact"));
        }
        settings.push(format!("revive: {}", revive.reviver));
    }
    if let Some(item) = validators.and_then(|validators| validators.item.as_ref()) {
        settings.push(format!("schema: {item}"));
    }
    let _ = writeln!(out, "{indent}  }}),");
    let _ = writeln!(out, "{indent}  {{ {} }},", settings.join(", "));
    out.push_str(&variant.closing.replacen("})", ")", 1));
    let _ = writeln!(out, "}}");
    out
}

fn encoding_entry(property: &str, encoding: &BodyEncoding) -> Option<String> {
    let parts: Vec<String> = [
        encoding
            .style
            .map(|style| format!("style: {}", quote(style.as_str()))),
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
    (!parts.is_empty()).then(|| format!("{}: {{ {} }}", object_key(property), parts.join(", ")))
}

fn encodings(operation: &OperationNode) -> Vec<String> {
    form_contents(operation)
        .filter_map(|content| {
            let items: Vec<String> = content
                .encoding
                .iter()
                .filter_map(|(property, encoding)| encoding_entry(property, encoding))
                .collect();
            (!items.is_empty()).then(|| {
                format!(
                    "{}: {{ {} }}",
                    quote(content.media_type().essence()),
                    items.join(", ")
                )
            })
        })
        .collect()
}

fn styles(parameters: &[ParameterNode], encodings: &[String]) -> Option<String> {
    let mut entries: Vec<String> = ParameterLocation::ALL
        .into_iter()
        .filter_map(|location| {
            let key = location.name();
            let items: Vec<String> = parameters
                .iter()
                .filter(|p| p.location == location)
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
                        .then(|| format!("{}: {{ {} }}", object_key(&p.name), parts.join(", ")))
                })
                .collect();
            (!items.is_empty())
                .then(|| format!("{key}: {{ {}, ...config.styles?.{key} }}", items.join(", ")))
        })
        .collect();
    if !encodings.is_empty() {
        entries.push(format!(
            "encodings: {{ {}, ...config.styles?.encodings }}",
            encodings.join(", ")
        ));
    }
    (!entries.is_empty()).then(|| format!("{{ ...config.styles, {} }}", entries.join(", ")))
}
