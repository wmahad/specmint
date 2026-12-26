use schemars::JsonSchema;
use serde::Deserialize;

use specmint::adapter::{OperationNode, ParameterLocation, SchemaMap, SchemaNode};
use specmint::config::{AffixNamingRule, CaseStyle, Mapped, TypeMapping};
use specmint::error::{Error, Result};
use specmint::naming::{Declaration, Naming, Scope, Slot, apply_affix_rule_with_suffix, quote};
use specmint::plugin::PluginContext;
use specmint::write::file_in;
use specmint_plugin_client::{
    ClientOptions, ClientReturnType, cannot_be_fetched, function_slot, options_required,
    runtime_file, sends_body,
};
use specmint_plugin_ts::{OperationTypeNames, OperationTypes, TsOptions};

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

pub const CLIENT_TYPES: [&str; 3] = ["Options", "ResponseErrorOf", "UnwrappedResult"];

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
        })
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
pub struct HookNames {
    pub file: String,
    pub hook: String,
    pub query_key: String,
    pub query_key_type: String,
    pub query_options: String,
    pub mutation_key: String,
    pub mutation_options: String,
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
        Self {
            file: name(CaseStyle::CamelCase, "", ""),
            hook: name(CaseStyle::PascalCase, "use", ""),
            query_key: name(CaseStyle::CamelCase, "", "QueryKey"),
            query_key_type: name(CaseStyle::PascalCase, "", "QueryKey"),
            query_options: name(CaseStyle::CamelCase, "", "QueryOptions"),
            mutation_key: name(CaseStyle::CamelCase, "", "MutationKey"),
            mutation_options: name(CaseStyle::CamelCase, "", "MutationOptions"),
        }
    }

    pub fn values(&self, kind: HookKind, hooks: bool) -> Vec<&str> {
        let mut names = match kind {
            HookKind::Query => vec![self.query_key.as_str(), self.query_options.as_str()],
            HookKind::Mutation => vec![self.mutation_key.as_str(), self.mutation_options.as_str()],
        };
        if hooks {
            names.push(&self.hook);
        }
        names
    }

    pub fn types(&self, kind: HookKind) -> Vec<&str> {
        match kind {
            HookKind::Query if self.query_key_type != self.query_key => {
                vec![self.query_key_type.as_str()]
            }
            HookKind::Query | HookKind::Mutation => Vec::new(),
        }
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
    key_holds_bigint: bool,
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
        format!("UnwrappedResult<{}>", self.responses_type())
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

    pub fn query_key_helper(&self) -> String {
        let url = quote(&self.key_url());
        let keyed = |part: &str| {
            if self.key_holds_bigint {
                format!("bigintsAsText({part})")
            } else {
                part.to_string()
            }
        };
        let first = if self.has_parameters(ParameterLocation::Path) {
            format!("{{ url: {url}, params: {} }}", keyed("options.path"))
        } else {
            format!("{{ url: {url} }}")
        };
        let mut entries = vec![first];
        if self.has_parameters(ParameterLocation::Query) {
            entries.push(format!(
                "...(options.query ? [{}] : [])",
                keyed("options.query")
            ));
        }
        if sends_body(self.operation()) {
            entries.push(format!(
                "...(options.body ? [{}] : [])",
                keyed("options.body")
            ));
        }
        let parameters = if self.key_reads_options() {
            self.options_parameter("options", self.options_type())
        } else {
            String::new()
        };
        let helper = if self.key_holds_bigint {
            KEY_HELPER
        } else {
            ""
        };
        format!(
            "{helper}export const {} = ({parameters}) => [{}] as const;\n\nexport type {} = ReturnType<typeof {}>;\n",
            self.names.query_key,
            entries.join(", "),
            self.names.query_key_type,
            self.names.query_key
        )
    }

    pub fn query_key_call(&self, options: &str) -> String {
        if self.key_reads_options() {
            format!("{}({options})", self.names.query_key)
        } else {
            format!("{}()", self.names.query_key)
        }
    }

    pub fn mutation_key_helper(&self) -> String {
        format!(
            "export const {} = () => [{{ url: {} }}] as const;\n",
            self.names.mutation_key,
            quote(&self.key_url())
        )
    }

    pub fn client_call(&self, arguments: &str, return_type: ClientReturnType) -> String {
        let call = format!("{}({arguments})", self.client_function);
        match return_type {
            ClientReturnType::Data => call,
            ClientReturnType::Full | ClientReturnType::Plain => format!("(await {call}).data"),
        }
    }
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

pub fn streaming_media_type(operation: &OperationNode) -> Option<String> {
    let success: Vec<&String> = operation
        .response_content
        .keys()
        .filter(|code| code.starts_with('2'))
        .collect();
    let codes: Vec<&String> = if success.is_empty() {
        operation
            .response_content
            .keys()
            .filter(|code| code.as_str() == "default")
            .collect()
    } else {
        success
    };
    codes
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
    pub client_runtime: String,
    operation_types: OperationTypes<'a>,
    naming: &'a Naming,
    operations: &'a [OperationNode],
    schemas: &'a SchemaMap,
    mapping: TypeMapping,
}

impl<'a> HookCore<'a> {
    pub fn new(ctx: &PluginContext<'a>, settings: HookSettings) -> Result<Self> {
        let client = ClientOptions::from_config(ctx.config)?;
        Ok(Self {
            settings,
            ts_file: TsOptions::from_config(ctx.config)?.output.path,
            client_runtime: runtime_file("client.ts"),
            client,
            operation_types: OperationTypes::new(ctx.naming, ctx.spec),
            naming: ctx.naming,
            operations: &ctx.spec.operations,
            schemas: &ctx.spec.schemas,
            mapping: ctx.config.adapter.type_mapping(),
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
            out.push(HookOperation {
                index,
                types,
                kind,
                import_path: group.import_path.clone(),
                client_function: functions.declared(self.naming, index, &operation.operation_id),
                options_required: options_required(operation),
                key_holds_bigint: kind == HookKind::Query && self.key_holds_bigint(operation),
                names: HookNames::new(
                    &operation.operation_id,
                    &self.naming.dedupe(&self.settings.slot(index)),
                ),
            });
        }
        Ok(out)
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
            .any(|schema| schema.reaches(self.schemas, &is_bigint))
    }

    pub fn warnings(&self) -> Vec<String> {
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
        warnings
    }

    fn shared_keys(&self) -> Vec<String> {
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
                    "{} and {last} have the same {plugin} query key for {}, since keys carry no method, so they can share one cache entry",
                    ids.join(", "),
                    quote(&url)
                ))
            })
            .collect()
    }

    pub fn declarations(&self, reserved: &[&str], hooks: bool) -> Result<Vec<Declaration>> {
        let barrel = Scope::File(self.settings.barrel());
        let file_names = Scope::FileNames(self.settings.file(""));
        let mut declarations = vec![Declaration::new(
            file_names.clone(),
            BARREL_NAME,
            Slot::Reserved,
        )];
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
                    .map(|name| Declaration::new(file.clone(), *name, Slot::Reserved)),
            );
            declarations.push(Declaration::new(
                file.clone(),
                &operation.client_function,
                function_slot(operation.index),
            ));
            for type_name in [
                operation.types.options_name(),
                operation.types.responses_name(),
            ] {
                declarations.push(Declaration::new(
                    file.clone(),
                    &type_name.name,
                    type_name.slot.clone(),
                ));
            }
            for name in operation
                .names
                .values(operation.kind, hooks)
                .into_iter()
                .chain(operation.names.types(operation.kind))
            {
                declarations.push(Declaration::new(file.clone(), name, slot.clone()));
                declarations.push(Declaration::new(barrel.clone(), name, slot.clone()));
            }
        }
        Ok(declarations)
    }
}
