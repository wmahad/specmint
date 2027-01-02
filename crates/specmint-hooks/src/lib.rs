mod custom_options;
mod file;
mod infinite;
mod keys;
mod page_type;

use indexmap::IndexMap;
use schemars::JsonSchema;
use serde::Deserialize;

use specmint::adapter::{OperationNode, ParameterLocation, ParsedSpec, PrimitiveKind, SchemaNode};
use specmint::config::{AffixNamingRule, CaseStyle, Mapped, OutputConfig, TypeMapping};
use specmint::cycles::resolve_ref_name;
use specmint::error::{Error, Result};
use specmint::naming::{Declaration, Naming, Scope, Slot, apply_affix_rule_with_suffix, quote};
use specmint::plugin::PluginContext;
use specmint::write::{StarterFile, file_in};
use specmint_plugin_client::{
    ClientOptions, ClientReturnType, cannot_be_fetched, function_slot, options_required,
    result_type_arguments, sends_body,
};
use specmint_plugin_ts::{
    LocalOperationTypes, OperationTypeNames, OperationTypes, SchemaTypeNames, TsOptions, TypeStyles,
};

use custom_options::CUSTOM_OPTIONS;
pub use custom_options::{CustomHook, CustomOptions, HOOK_OPTIONS};
pub use file::{CLIENT_CONFIG, HookFile, HookOptionsTypes};
use infinite::PagingInput;
pub use infinite::{Infinite, InfiniteOptions, InfiniteSetting, Paging, ParamPath};
pub use keys::{KeyEntry, KeyFormat, KeyOptions, KeyPrefix, KeyPreset, not_null};
use page_type::Types;

const DEFAULT_QUERY_METHODS: [&str; 1] = ["GET"];

const DEFAULT_MUTATION_METHODS: [&str; 4] = ["POST", "PUT", "PATCH", "DELETE"];

const HTTP_METHODS: [&str; 8] = [
    "GET", "PUT", "POST", "DELETE", "OPTIONS", "HEAD", "PATCH", "TRACE",
];

const STREAMING_MEDIA_TYPES: [&str; 3] = [
    "text/event-stream",
    "application/x-ndjson",
    "application/jsonl",
];

pub const CLIENT_TYPES: [&str; 4] = [
    "Options",
    "ResponseErrorOf",
    "UnwrappedResult",
    "RequestResult",
];

const BARREL_NAME: &str = "index";

const KEY_HELPER_NAMES: [&str; 2] = ["BigintsAsText", "bigintsAsText"];

const KEY_HELPER: &str = r#"type BigintsAsText<T> = T extends bigint
  ? string
  : T extends Date | Blob
    ? T
    : T extends object
      ? { [K in keyof T]: BigintsAsText<T[K]> }
      : T;

function bigintsAsText<T>(value: T): BigintsAsText<T>;
function bigintsAsText(value: unknown): unknown {
  if (typeof value === 'bigint') return value.toString();
  if (Array.isArray(value)) return value.map(bigintsAsText);
  if (typeof value !== 'object' || value === null || Object.getPrototypeOf(value) !== Object.prototype) return value;
  return Object.fromEntries(Object.entries(value).map(([key, entry]) => [key, bigintsAsText(entry)]));
}

"#;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct MethodGroupOptions {
    #[serde(default)]
    pub methods: Option<Vec<String>>,
    #[serde(default)]
    pub import_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum MethodGroupSetting {
    Switch(bool),
    Options(MethodGroupOptions),
}

impl Default for MethodGroupSetting {
    fn default() -> Self {
        Self::Switch(true)
    }
}

impl MethodGroupSetting {
    pub fn or_import_path(&self, import_path: &str) -> Self {
        let options = match self {
            Self::Switch(false) => return self.clone(),
            Self::Switch(true) => MethodGroupOptions::default(),
            Self::Options(options) => options.clone(),
        };
        Self::Options(MethodGroupOptions {
            import_path: options
                .import_path
                .or_else(|| Some(import_path.to_string())),
            ..options
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SuspenseOptions {}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SuspenseSetting {
    Switch(bool),
    Options(SuspenseOptions),
}

impl Default for SuspenseSetting {
    fn default() -> Self {
        Self::Switch(false)
    }
}

impl SuspenseSetting {
    fn is_on(&self) -> bool {
        !matches!(self, Self::Switch(false))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum HookReturnType {
    #[default]
    Data,
    Full,
}

pub fn check_return_type(
    plugin: &str,
    return_type: HookReturnType,
    client: ClientReturnType,
) -> Result<()> {
    if return_type == HookReturnType::Full && client == ClientReturnType::Data {
        return Err(Error::config(format!(
            "plugins.{plugin}.returnType `full` needs the client's whole result, but plugins.client.returnType is `data`, which resolves to the body alone. Set plugins.client.returnType to `full` or `plain`, or plugins.{plugin}.returnType to `data`."
        )));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryVariant {
    Query,
    Suspense,
    Infinite,
    SuspenseInfinite,
}

impl QueryVariant {
    pub const ALL: [Self; 4] = [
        Self::Query,
        Self::Suspense,
        Self::Infinite,
        Self::SuspenseInfinite,
    ];

    pub fn suspense(self) -> bool {
        matches!(self, Self::Suspense | Self::SuspenseInfinite)
    }

    pub fn infinite(self) -> bool {
        matches!(self, Self::Infinite | Self::SuspenseInfinite)
    }

    fn part(self) -> &'static str {
        match self {
            Self::Query => "",
            Self::Suspense => "Suspense",
            Self::Infinite => "Infinite",
            Self::SuspenseInfinite => "SuspenseInfinite",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookKind {
    Query,
    Mutation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodGroup {
    pub methods: Vec<String>,
    pub import_path: String,
}

#[derive(Debug, Clone)]
pub struct HookSettings {
    pub plugin: &'static str,
    pub output_path: String,
    pub query: Option<MethodGroup>,
    pub mutation: Option<MethodGroup>,
    pub suspense: bool,
    pub infinite: Option<Infinite>,
    pub return_type: HookReturnType,
    pub query_key: KeyFormat,
    pub mutation_key: KeyFormat,
    pub custom_options: Option<CustomHook>,
    pub bigint_keys: bool,
}

impl HookSettings {
    pub fn new(
        plugin: &'static str,
        output_path: &str,
        query: &MethodGroupSetting,
        mutation: &MethodGroupSetting,
        import_path: &str,
    ) -> Result<Self> {
        if output_path.ends_with(".ts") {
            return Err(Error::config(format!(
                "plugins.{plugin}.output.path is a directory, one file per operation goes in it, but it is `{output_path}`"
            )));
        }
        Ok(Self {
            plugin,
            output_path: output_path.to_string(),
            query: group(plugin, "query", query, &DEFAULT_QUERY_METHODS, import_path)?,
            mutation: group(
                plugin,
                "mutation",
                mutation,
                &DEFAULT_MUTATION_METHODS,
                import_path,
            )?,
            suspense: false,
            infinite: None,
            return_type: HookReturnType::Data,
            query_key: KeyFormat::default(),
            mutation_key: KeyFormat::default(),
            custom_options: None,
            bigint_keys: false,
        })
    }

    pub fn with_variants(
        mut self,
        suspense: &SuspenseSetting,
        infinite: &InfiniteSetting,
    ) -> Result<Self> {
        self.suspense = suspense.is_on();
        self.infinite = Infinite::from_setting(self.plugin, infinite)?;
        Ok(self)
    }

    pub fn with_keys(mut self, query: &KeyOptions, mutation: &KeyOptions) -> Result<Self> {
        self.query_key = KeyFormat::from_options(self.plugin, "queryKey", query)?;
        self.mutation_key = KeyFormat::from_options(self.plugin, "mutationKey", mutation)?;
        Ok(self)
    }

    pub fn with_custom_options(
        mut self,
        options: Option<&CustomOptions>,
        reserved: &[&str],
    ) -> Result<Self> {
        let reserved: Vec<&str> = reserved
            .iter()
            .chain(&CLIENT_TYPES)
            .chain(&KEY_HELPER_NAMES)
            .copied()
            .collect();
        self.custom_options = options
            .map(|options| CustomHook::from_options(self.plugin, options, &reserved))
            .transpose()?;
        Ok(self)
    }

    pub fn with_bigint_keys(mut self) -> Self {
        self.bigint_keys = true;
        self
    }

    pub fn starter_files(&self, output: &OutputConfig, hooks: bool) -> Vec<StarterFile> {
        self.custom_options
            .iter()
            .filter_map(|custom| custom.starter(self.plugin, &self.output_path, output, hooks))
            .collect()
    }

    fn key_format(&self, kind: HookKind) -> &KeyFormat {
        match kind {
            HookKind::Query => &self.query_key,
            HookKind::Mutation => &self.mutation_key,
        }
    }

    pub fn with_return_type(mut self, return_type: HookReturnType) -> Self {
        self.return_type = return_type;
        self
    }

    pub fn kind_of(&self, operation: &OperationNode) -> Option<HookKind> {
        self.group_of(operation).map(|(kind, _)| kind)
    }

    fn group_of(&self, operation: &OperationNode) -> Option<(HookKind, &MethodGroup)> {
        fn listed<'g>(group: &'g Option<MethodGroup>, method: &str) -> Option<&'g MethodGroup> {
            group.as_ref().filter(|group| {
                group
                    .methods
                    .iter()
                    .any(|listed| listed.eq_ignore_ascii_case(method))
            })
        }
        listed(&self.query, &operation.method)
            .map(|group| (HookKind::Query, group))
            .or_else(|| {
                listed(&self.mutation, &operation.method).map(|group| (HookKind::Mutation, group))
            })
    }

    pub fn file(&self, name: &str) -> String {
        file_in(&self.output_path, name)
    }

    pub fn barrel(&self) -> String {
        self.file(&format!("{BARREL_NAME}.ts"))
    }

    fn slot(&self, index: usize) -> Slot {
        Slot::operation(index, self.plugin)
    }
}

fn group(
    plugin: &str,
    key: &str,
    setting: &MethodGroupSetting,
    default_methods: &[&str],
    default_import_path: &str,
) -> Result<Option<MethodGroup>> {
    let options = match setting {
        MethodGroupSetting::Switch(false) => return Ok(None),
        MethodGroupSetting::Switch(true) => MethodGroupOptions::default(),
        MethodGroupSetting::Options(options) => options.clone(),
    };
    let methods: Vec<String> = match options.methods {
        Some(methods) => methods,
        None => default_methods.iter().map(|m| m.to_string()).collect(),
    };
    if let Some(unknown) = methods
        .iter()
        .find(|method| !HTTP_METHODS.iter().any(|m| m.eq_ignore_ascii_case(method)))
    {
        return Err(Error::config(format!(
            "plugins.{plugin}.{key}.methods: `{unknown}` is not an HTTP method an OpenAPI operation can have ({})",
            HTTP_METHODS.join(", ")
        )));
    }
    Ok(Some(MethodGroup {
        methods,
        import_path: options
            .import_path
            .unwrap_or_else(|| default_import_path.to_string()),
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryNames {
    pub hook: String,
    pub key: String,
    pub key_type: String,
    pub options: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MutationNames {
    pub hook: String,
    pub key: String,
    pub key_type: String,
    pub arg_type: String,
    pub options: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookNames {
    pub file: String,
    pub queries: [QueryNames; 4],
    pub mutation: MutationNames,
}

impl HookNames {
    pub fn new(operation_id: &str, dedupe: &str) -> Self {
        let name = |case: CaseStyle, prefix: &str, suffix: &str| {
            apply_affix_rule_with_suffix(
                operation_id,
                dedupe,
                &AffixNamingRule {
                    case,
                    prefix: prefix.to_string(),
                    suffix: suffix.to_string(),
                },
            )
        };
        let query = |variant: QueryVariant| {
            let part = variant.part();
            QueryNames {
                hook: name(CaseStyle::PascalCase, "use", part),
                key: name(CaseStyle::CamelCase, "", &format!("{part}QueryKey")),
                key_type: name(CaseStyle::PascalCase, "", &format!("{part}QueryKey")),
                options: name(CaseStyle::CamelCase, "", &format!("{part}QueryOptions")),
            }
        };
        Self {
            file: name(CaseStyle::CamelCase, "", ""),
            queries: QueryVariant::ALL.map(query),
            mutation: MutationNames {
                hook: name(CaseStyle::PascalCase, "use", ""),
                key: name(CaseStyle::CamelCase, "", "MutationKey"),
                key_type: name(CaseStyle::PascalCase, "", "MutationKey"),
                arg_type: name(CaseStyle::PascalCase, "", "MutationArg"),
                options: name(CaseStyle::CamelCase, "", "MutationOptions"),
            },
        }
    }

    pub fn query(&self, variant: QueryVariant) -> &QueryNames {
        &self.queries[variant as usize]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Skip {
    NoMethodGroup,
    NoClientFunction,
    Streams(String),
}

pub struct HookOperation<'t, 'a> {
    pub index: usize,
    pub types: &'t OperationTypeNames<'a>,
    pub kind: HookKind,
    pub import_path: String,
    pub client_function: String,
    pub options_required: bool,
    pub names: HookNames,
    pub suspense: bool,
    pub paging: Option<Paging>,
    pub return_type: HookReturnType,
    pub client_return_type: ClientReturnType,
    pub local_types: LocalOperationTypes,
    pub returns_blob: bool,
    types_namespace: Option<String>,
    key_holds_bigint: bool,
    key_format: KeyFormat,
}

impl HookOperation<'_, '_> {
    pub fn operation(&self) -> &OperationNode {
        self.types.operation()
    }

    pub fn options_type(&self) -> &str {
        self.types.options()
    }

    pub fn responses_type(&self) -> &str {
        self.types.responses()
    }

    pub fn data_type(&self) -> String {
        match self.return_type {
            HookReturnType::Data => format!("UnwrappedResult<{}>", self.responses_type()),
            HookReturnType::Full => {
                format!(
                    "RequestResult<{}>",
                    result_type_arguments(self.types, "true", false)
                )
            }
        }
    }

    pub fn header_types(&self) -> Vec<&str> {
        if self.return_type == HookReturnType::Data {
            return Vec::new();
        }
        let mut names: Vec<&str> = Vec::new();
        let declared = self
            .operation()
            .responses
            .keys()
            .filter_map(|code| self.types.response_headers(code));
        for name in declared {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    fn used_types(&self) -> Vec<(&str, Slot)> {
        let own = [self.types.options_name(), self.types.responses_name()]
            .map(|type_name| (type_name.name.as_str(), type_name.slot.clone()));
        let headers = self
            .header_types()
            .into_iter()
            .map(|name| (name, Slot::Reserved));
        own.into_iter().chain(headers).collect()
    }

    pub fn value_import(&self) -> Option<&(String, Slot)> {
        self.value_from_types()
            .filter(|_| self.types_namespace.is_none())
    }

    fn value_from_types(&self) -> Option<&(String, Slot)> {
        self.paging.as_ref()?.value_import.as_ref()
    }

    pub fn namespace_import(&self) -> Option<String> {
        if self.value_from_types().is_some() {
            let namespace = self.types_namespace.as_ref()?;
            return Some(format!("import * as {namespace}"));
        }
        let namespace = self.local_types.namespace(self.used_types())?;
        Some(format!("import type * as {namespace}"))
    }

    pub fn type_imports(&self) -> Vec<(String, Slot)> {
        let value = self.value_import().map(|(name, _)| name);
        self.local_types
            .imports(self.used_types())
            .filter(|(name, _)| value != Some(name))
            .collect()
    }

    pub fn client_types(&self) -> [&'static str; 3] {
        let data = match self.return_type {
            HookReturnType::Data => "UnwrappedResult",
            HookReturnType::Full => "RequestResult",
        };
        ["Options", "ResponseErrorOf", data]
    }

    pub fn variants(&self, hooks: bool) -> Vec<QueryVariant> {
        if self.kind != HookKind::Query {
            return Vec::new();
        }
        let suspense = self.suspense && hooks;
        let infinite = self.paging.is_some();
        QueryVariant::ALL
            .into_iter()
            .filter(|variant| match variant {
                QueryVariant::Query => true,
                QueryVariant::Suspense => suspense,
                QueryVariant::Infinite => infinite,
                QueryVariant::SuspenseInfinite => suspense && infinite,
            })
            .collect()
    }

    pub fn values(&self, hooks: bool) -> Vec<&str> {
        match self.kind {
            HookKind::Query => self
                .variants(hooks)
                .into_iter()
                .flat_map(|variant| {
                    let names = self.names.query(variant);
                    let mut values = vec![names.key.as_str(), names.options.as_str()];
                    if hooks {
                        values.push(names.hook.as_str());
                    }
                    values
                })
                .collect(),
            HookKind::Mutation => {
                let names = &self.names.mutation;
                let mut values = vec![names.key.as_str(), names.options.as_str()];
                if hooks {
                    values.push(names.hook.as_str());
                }
                values
            }
        }
    }

    pub fn types(&self, hooks: bool) -> Vec<&str> {
        self.variants(hooks)
            .into_iter()
            .map(|variant| self.names.query(variant))
            .filter(|names| names.key_type != names.key)
            .map(|names| names.key_type.as_str())
            .collect()
    }

    pub fn page_param_type(&self) -> Option<&str> {
        self.paging
            .as_ref()
            .map(|paging| paging.page_param_type.as_str())
    }

    pub fn error_type(&self) -> String {
        format!("ResponseErrorOf<{}> | Error", self.responses_type())
    }

    pub fn options_parameter(&self, name: &str, type_name: &str) -> String {
        if self.options_required {
            format!("{name}: {type_name}")
        } else {
            format!("{name}: {type_name} = {{}}")
        }
    }

    pub fn key_url(&self) -> String {
        key_url(&self.operation().code_path())
    }

    fn has_parameters(&self, location: ParameterLocation) -> bool {
        self.operation()
            .parameters
            .iter()
            .any(|parameter| parameter.location == location)
    }

    pub fn key_reads_options(&self) -> bool {
        self.kind == HookKind::Query
            && (self.has_parameters(ParameterLocation::Path)
                || self.has_parameters(ParameterLocation::Query)
                || sends_body(self.operation()))
    }

    pub fn key_helper(&self) -> &'static str {
        if self.key_holds_bigint {
            KEY_HELPER
        } else {
            ""
        }
    }

    pub fn query_key_helper(&self, variant: QueryVariant) -> String {
        let names = self.names.query(variant);
        let keyed = |part: &str| {
            if self.key_holds_bigint {
                format!("bigintsAsText({part})")
            } else {
                part.to_string()
            }
        };
        let mut first = vec![self.key_format.source(&self.key_url(), &self.names.file)];
        if self.has_parameters(ParameterLocation::Path) {
            first.push(format!("params: {}", keyed("options.path")));
        }
        if variant.infinite() {
            first.push("infinite: true".to_string());
        }
        let mut entries = vec![format!("{{ {} }}", first.join(", "))];
        if self.has_parameters(ParameterLocation::Query) {
            entries.push(format!(
                "...(options.query ? [{}] : [])",
                keyed("options.query")
            ));
        }
        if sends_body(self.operation()) {
            entries.push(format!(
                "...(options.body !== undefined ? [{}] : [])",
                keyed("options.body")
            ));
        }
        let parameters = if self.key_reads_options() {
            self.options_parameter("options", self.options_type())
        } else {
            String::new()
        };
        format!(
            "export const {} = ({parameters}) => {} as const;\n\nexport type {} = ReturnType<typeof {}>;\n",
            names.key,
            self.key_format.array(&self.names.file, &entries),
            names.key_type,
            names.key
        )
    }

    pub fn query_key_call(&self, variant: QueryVariant, options: &str) -> String {
        let key = &self.names.query(variant).key;
        if self.key_reads_options() {
            format!("{key}({options})")
        } else {
            format!("{key}()")
        }
    }

    pub fn query_fn(&self, variant: QueryVariant) -> String {
        let Some(paging) = self.paging.as_ref().filter(|_| variant.infinite()) else {
            return format!(
                "{}({{ signal }}) => {}",
                self.async_keyword(),
                self.client_call("{ ...options, signal, throwOnError: true }")
            );
        };
        let arguments = format!(
            "{{ ...options, query: {{ ...options.query, {} }} as NonNullable<{}['query']>, signal, throwOnError: true }}",
            paging.page_value(),
            self.options_type()
        );
        format!(
            "{}({{ signal, pageParam }}) => {}",
            self.async_keyword(),
            self.client_call(&arguments)
        )
    }

    pub fn mutation_fn(&self) -> String {
        format!(
            "{}(variables) => {}",
            self.async_keyword(),
            self.client_call("{ ...config, ...variables, throwOnError: true }")
        )
    }

    pub fn mutation_key_helper(&self) -> String {
        format!(
            "export const {} = () => {} as const;\n",
            self.names.mutation.key,
            key_base(&self.key_format, &self.key_url(), &self.names.file)
        )
    }

    fn reads_data(&self) -> bool {
        self.return_type == HookReturnType::Data && self.client_return_type.client_call_is_async()
    }

    pub fn async_keyword(&self) -> &'static str {
        if self.reads_data() { "async " } else { "" }
    }

    pub fn client_call(&self, arguments: &str) -> String {
        let call = format!("{}({arguments})", self.client_function);
        if self.reads_data() {
            format!("(await {call}).data")
        } else {
            call
        }
    }
}

fn key_base(format: &KeyFormat, url: &str, operation_id: &str) -> String {
    let first = format!("{{ {} }}", format.source(url, operation_id));
    format.array(operation_id, &[first])
}

fn key_url(path: &str) -> String {
    let mut url = String::new();
    let mut rest = path;
    while let Some((before, after)) = rest.split_once('{') {
        url.push_str(before);
        match after.split_once('}') {
            Some((name, tail)) => {
                url.push(':');
                url.push_str(name);
                rest = tail;
            }
            None => {
                url.push('{');
                rest = after;
            }
        }
    }
    url.push_str(rest);
    url
}

fn success_codes<T>(responses: &IndexMap<String, T>) -> Vec<&String> {
    let success: Vec<&String> = responses
        .keys()
        .filter(|code| code.starts_with('2'))
        .collect();
    if success.is_empty() {
        responses
            .keys()
            .filter(|code| code.as_str() == "default")
            .collect()
    } else {
        success
    }
}

pub fn streaming_media_type(operation: &OperationNode) -> Option<String> {
    success_codes(&operation.response_content)
        .into_iter()
        .flat_map(|code| &operation.response_content[code])
        .map(|content| content.media_type().essence().to_string())
        .find(|essence| STREAMING_MEDIA_TYPES.contains(&essence.as_str()))
}

fn classify<'s>(
    settings: &'s HookSettings,
    operation: &OperationNode,
) -> std::result::Result<(HookKind, &'s MethodGroup), Skip> {
    if cannot_be_fetched(operation) {
        return Err(Skip::NoClientFunction);
    }
    let group = settings.group_of(operation).ok_or(Skip::NoMethodGroup)?;
    match streaming_media_type(operation) {
        Some(media_type) => Err(Skip::Streams(media_type)),
        None => Ok(group),
    }
}

pub fn skip_reason(settings: &HookSettings, operation: &OperationNode) -> Option<Skip> {
    classify(settings, operation).err()
}

pub struct HookCore<'a> {
    pub settings: HookSettings,
    pub client: ClientOptions,
    pub ts_file: String,
    operation_types: OperationTypes<'a>,
    naming: &'a Naming,
    operations: &'a [OperationNode],
    spec: &'a ParsedSpec,
    ts: TsOptions,
    styles: TypeStyles,
    mapping: TypeMapping,
    pagings: Vec<Option<PagingOutcome>>,
}

type PagingOutcome = std::result::Result<Paging, String>;

impl<'a> HookCore<'a> {
    pub fn new(
        ctx: &PluginContext<'a>,
        settings: HookSettings,
        types_namespace: Option<String>,
    ) -> Result<Self> {
        let client = ClientOptions::from_config(ctx.config)?;
        check_return_type(settings.plugin, settings.return_type, client.return_type)?;
        let ts = TsOptions::from_config(ctx.config)?;
        let mut core = Self {
            settings,
            ts_file: ts.output.path.clone(),
            styles: ts.styles()?,
            ts,
            client,
            operation_types: OperationTypes::new(ctx.naming, ctx.spec)
                .in_namespace(types_namespace),
            naming: ctx.naming,
            operations: &ctx.spec.operations,
            spec: ctx.spec,
            mapping: ctx.config.adapter.type_mapping(),
            pagings: Vec::new(),
        };
        core.pagings = core
            .operation_types
            .iter()
            .map(|types| match classify(&core.settings, types.operation()) {
                Ok((HookKind::Query, _)) => core.paging_input(types)?.resolve(),
                _ => None,
            })
            .collect();
        Ok(core)
    }

    fn paging_input<'s>(&'s self, names: &'s OperationTypeNames<'a>) -> Option<PagingInput<'s>> {
        Some(PagingInput {
            plugin: self.settings.plugin,
            infinite: self.settings.infinite.as_ref()?,
            types: Types::new(
                SchemaTypeNames::new(self.naming, &self.styles, &self.spec.schemas)
                    .in_namespace(self.operation_types.namespace()),
            ),
            schemas: &self.spec.schemas,
            names,
            return_type: self.settings.return_type,
        })
    }

    pub fn operations(&self) -> Result<Vec<HookOperation<'_, 'a>>> {
        let functions = self.client.function_names()?;
        let mut out = Vec::new();
        for (index, types) in self.operation_types.iter().enumerate() {
            let operation = types.operation();
            let Ok((kind, group)) = classify(&self.settings, operation) else {
                continue;
            };
            let paging = self.pagings[index]
                .as_ref()
                .and_then(|outcome| outcome.as_ref().ok())
                .cloned();
            let mut operation = HookOperation {
                index,
                types,
                kind,
                import_path: group.import_path.clone(),
                client_function: functions.declared(self.naming, index, &operation.operation_id),
                options_required: options_required(operation),
                returns_blob: self.returns_blob(operation),
                key_holds_bigint: kind == HookKind::Query
                    && !self.settings.bigint_keys
                    && self.key_holds_bigint(operation),
                key_format: self.settings.key_format(kind).clone(),
                names: HookNames::new(
                    &operation.operation_id,
                    &self.naming.dedupe(&self.settings.slot(index)),
                ),
                suspense: self.settings.suspense,
                paging,
                return_type: self.settings.return_type,
                client_return_type: self.client.return_type,
                local_types: self.ts.local_operation_types(
                    self.naming,
                    self.spec,
                    &self.operation_types,
                    std::iter::empty(),
                )?,
                types_namespace: self.operation_types.namespace().map(str::to_string),
            };
            operation.local_types = self.ts.local_operation_types(
                self.naming,
                self.spec,
                &self.operation_types,
                operation.used_types().into_iter().map(|(name, _)| name),
            )?;
            out.push(operation);
        }
        Ok(out)
    }

    fn returns_blob(&self, operation: &OperationNode) -> bool {
        let contents = &operation.response_content;
        success_codes(contents)
            .into_iter()
            .flat_map(|code| &contents[code])
            .any(|content| {
                let media_type = content.media_type();
                media_type.is_binary()
                    || match &content.schema {
                        None => media_type.essence() == "*/*",
                        Some(schema) => !media_type.is_json() && self.is_binary_string(schema),
                    }
            })
    }

    fn is_binary_string(&self, schema: &SchemaNode) -> bool {
        let schema = match schema {
            SchemaNode::Ref { name } => self
                .spec
                .schemas
                .get(resolve_ref_name(name, &self.spec.schemas)),
            schema => Some(schema),
        };
        matches!(
            schema,
            Some(SchemaNode::Primitive { primitive: PrimitiveKind::String, format: Some(format), .. }) if format == "binary"
        )
    }

    fn key_holds_bigint(&self, operation: &OperationNode) -> bool {
        let is_bigint = |node: &SchemaNode| self.mapping.of(node) == Some(Mapped::Bigint);
        let parameters = operation
            .parameters
            .iter()
            .filter(|parameter| {
                matches!(
                    parameter.location,
                    ParameterLocation::Path | ParameterLocation::Query
                )
            })
            .map(|parameter| &parameter.schema);
        let bodies = operation
            .request_body
            .iter()
            .chain(
                operation
                    .request_content
                    .iter()
                    .filter_map(|content| content.schema.as_ref()),
            )
            .filter(|_| sends_body(operation));
        parameters
            .chain(bodies)
            .any(|schema| schema.reaches(&self.spec.schemas, &is_bigint))
    }

    pub fn warnings(&self, hooks: bool) -> Vec<String> {
        let plugin = self.settings.plugin;
        let mut warnings: Vec<String> = self
            .operations
            .iter()
            .filter_map(|operation| {
                let id = &operation.operation_id;
                let method = operation.method.to_ascii_uppercase();
                Some(match skip_reason(&self.settings, operation)? {
                    Skip::NoClientFunction => format!(
                        "the client writes no function for the {method} operation {id}, so {plugin} writes nothing for it"
                    ),
                    Skip::NoMethodGroup => format!(
                        "{plugin} writes nothing for {id}, since {method} is in neither plugins.{plugin}.query.methods nor plugins.{plugin}.mutation.methods"
                    ),
                    Skip::Streams(media_type) => format!(
                        "{id} streams its response as {media_type}, which a query or mutation cannot hold as one value, so {plugin} writes nothing for it; call its client function instead"
                    ),
                })
            })
            .collect();
        warnings.extend(self.shared_keys());
        warnings.extend(self.unused_keys());
        if self.settings.suspense && !hooks {
            warnings.push(format!(
                "plugins.{plugin}.suspense needs plugins.{plugin}.hooks, since suspense queries are read through hooks, so {plugin} writes no suspense hooks; switch on hooks"
            ));
        }
        if let Some(custom) = self.settings.custom_options.as_ref().filter(|_| !hooks) {
            warnings.push(format!(
                "plugins.{plugin}.customOptions needs plugins.{plugin}.hooks, since only hooks call {}, so it is ignored; switch on hooks",
                custom.name
            ));
        }
        warnings.extend(self.infinite_warnings());
        warnings
    }

    fn infinite_warnings(&self) -> Vec<String> {
        let plugin = self.settings.plugin;
        let Some(infinite) = &self.settings.infinite else {
            return Vec::new();
        };
        let mut warnings: Vec<String> = infinite
            .ignored_paths()
            .map(|(path, function)| {
                format!(
                    "plugins.{plugin}.infinite.{path} is ignored, since plugins.{plugin}.infinite.{function} is set and is written instead; remove one of the two"
                )
            })
            .collect();
        let mut matched = false;
        for (types, paging) in self.operation_types.iter().zip(&self.pagings) {
            let operation = types.operation();
            let (Some(paging), Some(input)) = (paging, self.paging_input(types)) else {
                continue;
            };
            matched = true;
            let id = &operation.operation_id;
            match paging {
                Err(reason) => warnings.push(format!(
                    "{plugin} writes no infinite query for {id}: {reason}"
                )),
                Ok(_) if input.reads_no_content() => warnings.push(format!(
                    "{id}: its success response has no content, so its infinite query pages over nothing{}",
                    if infinite.counts_pages() {
                        " and, counting pages, never runs out of them"
                    } else {
                        ""
                    }
                )),
                Ok(_) if infinite.counts_pages() && input.counts_past_the_end() => {
                    warnings.push(format!(
                        "{id}: the default infinite page params stop at an empty array, but its response is not an array, so its infinite query never runs out of pages; set plugins.{plugin}.infinite.nextParam or plugins.{plugin}.infinite.getNextPageParam to read the next page from the response"
                    ))
                }
                Ok(_) => {}
            }
        }
        if !matched {
            warnings.push(format!(
                "no query operation takes the `{}` query parameter that plugins.{plugin}.infinite.queryParam names, so {plugin} writes no infinite queries",
                infinite.query_param
            ));
        }
        warnings
    }

    fn unused_keys(&self) -> Vec<String> {
        let plugin = self.settings.plugin;
        let settings = &self.settings;
        [
            ("query", settings.query.is_none(), &settings.query_key),
            (
                "mutation",
                settings.mutation.is_none(),
                &settings.mutation_key,
            ),
        ]
        .into_iter()
        .filter(|(_, off, format)| *off && **format != KeyFormat::default())
        .map(|(group, _, _)| {
            format!(
                "plugins.{plugin}.{group}Key is ignored, since plugins.{plugin}.{group} is `false`"
            )
        })
        .collect()
    }

    fn shared_keys(&self) -> Vec<String> {
        if self.settings.query_key.holds_operation_id() {
            return Vec::new();
        }
        let plugin = self.settings.plugin;
        let mut keys: Vec<(String, Vec<&str>)> = Vec::new();
        for operation in self.operations {
            let Ok((HookKind::Query, _)) = classify(&self.settings, operation) else {
                continue;
            };
            let url = key_url(&operation.code_path());
            match keys.iter_mut().find(|(seen, _)| *seen == url) {
                Some((_, ids)) => ids.push(&operation.operation_id),
                None => keys.push((url, vec![&operation.operation_id])),
            }
        }
        keys.into_iter()
            .filter_map(|(url, mut ids)| {
                let last = ids.pop()?;
                if ids.is_empty() {
                    return None;
                }
                Some(format!(
                    "{} and {last} have the same {plugin} query key for {}, since keys carry no method, so they can share one cache entry; set plugins.{plugin}.queryKey.preset to `operationId` to keep them apart",
                    ids.join(", "),
                    quote(&url)
                ))
            })
            .collect()
    }

    pub fn declarations(&self, reserved: &[&str], hooks: bool) -> Result<Vec<Declaration>> {
        self.declarations_of(reserved, hooks, |operation| {
            operation
                .values(hooks)
                .into_iter()
                .chain(operation.types(hooks))
                .collect()
        })
    }

    pub fn declarations_of(
        &self,
        reserved: &[&str],
        hooks: bool,
        exports: impl for<'o> Fn(&'o HookOperation<'_, '_>) -> Vec<&'o str>,
    ) -> Result<Vec<Declaration>> {
        let barrel = Scope::File(self.settings.barrel());
        let file_names = Scope::FileNames(self.settings.file(""));
        let mut declarations = vec![Declaration::new(
            file_names.clone(),
            BARREL_NAME,
            Slot::Reserved,
        )];
        let custom = self.settings.custom_options.as_ref().filter(|_| hooks);
        let custom_names: Vec<&str> = custom
            .iter()
            .flat_map(|custom| [HOOK_OPTIONS, CUSTOM_OPTIONS, custom.name.as_str()])
            .collect();
        if let Some(custom) = custom {
            declarations.push(Declaration::new(
                barrel.clone(),
                HOOK_OPTIONS,
                Slot::Reserved,
            ));
            declarations.extend(
                std::iter::once(HOOK_OPTIONS)
                    .chain(custom.file_name())
                    .map(|name| Declaration::new(file_names.clone(), name, Slot::Reserved)),
            );
        }
        for operation in self.operations()? {
            let slot = self.settings.slot(operation.index);
            let file = Scope::File(self.settings.file(&format!("{}.ts", operation.names.file)));
            declarations.push(Declaration::new(
                file_names.clone(),
                &operation.names.file,
                slot.clone(),
            ));
            declarations.extend(
                reserved
                    .iter()
                    .chain(CLIENT_TYPES.iter())
                    .chain(KEY_HELPER_NAMES.iter())
                    .chain(&custom_names)
                    .map(|name| Declaration::new(file.clone(), *name, Slot::Reserved)),
            );
            declarations.push(Declaration::new(
                file.clone(),
                &operation.client_function,
                function_slot(operation.index),
            ));
            let declared = operation
                .local_types
                .declared
                .iter()
                .map(|type_name| (type_name.name.clone(), type_name.slot.clone()));
            for (name, type_slot) in operation
                .type_imports()
                .into_iter()
                .chain(operation.value_import().cloned())
                .chain(declared)
            {
                declarations.push(Declaration::new(file.clone(), name, type_slot));
            }
            for name in exports(&operation) {
                declarations.push(Declaration::new(file.clone(), name, slot.clone()));
                declarations.push(Declaration::new(barrel.clone(), name, slot.clone()));
            }
        }
        Ok(declarations)
    }
}
