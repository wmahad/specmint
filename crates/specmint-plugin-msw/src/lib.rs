use std::fmt::Write as _;
use std::path::PathBuf;

use indexmap::IndexSet;
use schemars::JsonSchema;
use serde::Deserialize;

use specmint::adapter::SchemaNode;
use specmint::adapter::without_default_port;
use specmint::config::{
    AffixNamingPatch, AffixNamingRule, CaseStyle, Config, OverrideKind, PluginOutput,
};
use specmint::error::Result;
use specmint::naming::{
    AffixNames, AffixOverride, Declaration, Naming, Scope, Slot, apply_affix_rule_with_suffix,
    is_identifier_name, property_key, quote,
};
use specmint::plugin::{ActiveDependency, OutputFile, Plugin, PluginContext};
use specmint_plugin_faker::FakerOptions;
use specmint_plugin_ts::{OperationTypeNames, OperationTypes, TsOptions, TypeName};

pub struct MswPlugin;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct MswOptions {
    #[serde(default = "default_output")]
    pub output: PluginOutput,
    #[serde(default)]
    pub parser: MswParser,
    #[serde(rename = "baseURL", default = "default_base_url")]
    pub base_url: String,
    #[serde(default)]
    pub handlers: bool,
    #[serde(default)]
    pub naming: AffixNamingPatch,
    #[serde(default)]
    pub overrides: Vec<AffixOverride>,
}

#[derive(Debug)]
pub struct HandlerNames(AffixNames);

impl HandlerNames {
    pub fn name(&self, operation_id: &str) -> String {
        self.suffixed(operation_id, "")
    }

    fn declared(&self, naming: &Naming, index: usize, operation_id: &str) -> String {
        self.suffixed(operation_id, &naming.dedupe(&handler_slot(index)))
    }

    fn suffixed(&self, operation_id: &str, dedupe: &str) -> String {
        apply_affix_rule_with_suffix(operation_id, dedupe, &self.0.rule_for(operation_id))
    }
}

fn handler_slot(index: usize) -> Slot {
    Slot::operation(index, "msw handler")
}

fn response_alias(naming: &Naming, handler: &str, code: &str) -> String {
    format!("{handler}Response{}", naming.status_code_name(code))
}

fn type_imports<'t>(names: &'t OperationTypeNames<'_>) -> impl Iterator<Item = &'t TypeName> {
    names
        .status_names()
        .map(|(_, type_name, _)| type_name)
        .chain(names.success_alias_name())
}

fn reply(json: &str, data: &str, fallback: &str, init: &str, may_be_blob: bool) -> String {
    let json = format!("{json}({data}{fallback}, {init})");
    if may_be_blob {
        format!("{data} instanceof Blob ? new HttpResponse({data}, {init}) : {json}")
    } else {
        json
    }
}

fn success_status_type<'t>(names: &'t OperationTypeNames<'_>) -> Option<&'t TypeName> {
    let success = names.success_status()?;
    names
        .status_names()
        .find(|(code, _, _)| *code == success)
        .map(|(_, type_name, _)| type_name)
}

fn success_type<'t>(names: &'t OperationTypeNames<'_>) -> Option<&'t TypeName> {
    names
        .success_alias_name()
        .or_else(|| success_status_type(names))
}

const PRELUDE_NAMES: [&str; 18] = [
    "Array",
    "bigintJson",
    "Number",
    "Object",
    "Parameters",
    "Promise",
    "Response",
    "delay",
    "http",
    "HttpResponse",
    "HttpHandler",
    "Resolver",
    "HandlerOptions",
    "HandlerUrlOptions",
    "HandlerInput",
    "isResolver",
    "isHandlerOptions",
    "normalizeHandlerInput",
];

fn default_naming() -> AffixNamingRule {
    AffixNamingRule {
        case: CaseStyle::CamelCase,
        prefix: String::new(),
        suffix: "Handler".into(),
    }
}

fn default_output() -> PluginOutput {
    PluginOutput::new("handlers.ts")
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MswParser {
    Faker,
    #[default]
    Data,
}

fn default_base_url() -> String {
    "*".into()
}

impl Default for MswOptions {
    fn default() -> Self {
        Self {
            output: default_output(),
            parser: MswParser::default(),
            base_url: default_base_url(),
            handlers: false,
            naming: AffixNamingPatch::default(),
            overrides: Vec::new(),
        }
    }
}

impl MswOptions {
    pub fn from_config(config: &Config) -> Result<Self> {
        config.plugins.section_or_default(MswPlugin.name())
    }

    pub fn handler_names(&self) -> Result<HandlerNames> {
        Ok(HandlerNames(AffixNames::new(
            default_naming().apply_patch(&self.naming),
            OverrideKind::OperationId,
            self.overrides.clone(),
            "plugins.msw.overrides",
        )?))
    }
}

impl Plugin for MswPlugin {
    fn name(&self) -> &'static str {
        "msw"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        &["ts", "faker"]
    }

    fn options_schema(&self, generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        generator.subschema_for::<MswOptions>()
    }

    fn check_options(&self, config: &Config) -> Result<()> {
        MswOptions::from_config(config).map(|_| ())
    }

    fn active_dependencies(&self, config: &Config) -> Result<Vec<ActiveDependency>> {
        let mut dependencies = vec![ActiveDependency {
            plugin: "ts",
            other_fix: None,
        }];
        if MswOptions::from_config(config)?.parser == MswParser::Faker {
            dependencies.push(ActiveDependency {
                plugin: "faker",
                other_fix: Some("set plugins.msw.parser to \"data\"".to_string()),
            });
        }
        Ok(dependencies)
    }

    fn writes_test_data(&self) -> bool {
        true
    }

    fn output_files(&self, config: &Config) -> Result<Vec<PathBuf>> {
        Ok(vec![PathBuf::from(
            MswOptions::from_config(config)?.output.path,
        )])
    }

    fn declared_names(&self, ctx: &PluginContext<'_>) -> Result<Vec<Declaration>> {
        let options = MswOptions::from_config(ctx.config)?;
        let handler_names = options.handler_names()?;
        let factory_names = FakerOptions::from_config(ctx.config)?.names()?;
        let scope = Scope::File(options.output.path.clone());
        let mut declarations = Vec::new();
        let mut declare = |name: String, slot: Slot| {
            declarations.push(Declaration::new(scope.clone(), name, slot));
        };
        for name in PRELUDE_NAMES {
            declare(name.to_string(), Slot::Reserved);
        }
        if options.handlers && !ctx.spec.operations.is_empty() {
            declare("createHandlers".to_string(), Slot::Reserved);
            declare("handlers".to_string(), Slot::Reserved);
        }
        let operation_types = OperationTypes::new(ctx.naming, ctx.spec);
        let local = TsOptions::from_config(ctx.config)?.local_operation_types(
            ctx.naming,
            ctx.spec,
            &operation_types,
            operation_types
                .iter()
                .flat_map(type_imports)
                .map(|type_name| type_name.name.as_str()),
        )?;
        for type_name in &local.declared {
            declare(type_name.name.clone(), type_name.slot.clone());
        }
        let used = operation_types
            .iter()
            .flat_map(type_imports)
            .map(|type_name| (type_name.name.as_str(), type_name.slot.clone()));
        for (name, slot) in local.imports(used) {
            declare(name, slot);
        }
        for (index, names) in operation_types.iter().enumerate() {
            let operation = names.operation();
            if options.parser == MswParser::Faker
                && let Some(success) = success_type(names)
            {
                declare(factory_names.operation(success), success.slot.clone());
            }
            let handler = handler_names.declared(ctx.naming, index, &operation.operation_id);
            declare(handler.clone(), handler_slot(index));
            for code in operation.responses.keys() {
                declare(
                    response_alias(ctx.naming, &handler, code),
                    handler_slot(index),
                );
            }
        }
        Ok(declarations)
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = MswOptions::from_config(ctx.config)?;
        let body = render_msw(ctx, &options)?;
        Ok(vec![OutputFile {
            relative_path: PathBuf::from(options.output.path),
            contents: body,
        }])
    }
}

fn render_msw(ctx: &PluginContext<'_>, msw_cfg: &MswOptions) -> Result<String> {
    let spec = ctx.spec;
    let naming = ctx.naming;
    let use_faker = msw_cfg.parser == MswParser::Faker;
    let ts_options = TsOptions::from_config(ctx.config)?;
    let types_file = ts_options.import_path(&ctx.config.output);
    let factories = FakerOptions::from_config(ctx.config)?;
    let factories_file = factories.import_path(&ctx.config.output);
    let factory_names = factories.names()?;
    let handler_names_for = msw_cfg.handler_names()?;

    let mut imported_types: IndexSet<String> = IndexSet::new();
    let mut factory_imports: IndexSet<String> = IndexSet::new();
    let mut handler_names: Vec<String> = Vec::new();

    let operation_types = OperationTypes::new(naming, spec);
    if operation_types.iter().next().is_none() {
        return Ok(String::new());
    }

    let base_url = match (msw_cfg.base_url.as_str(), &spec.base_url) {
        ("*", Some(server)) => server.as_str(),
        (configured, _) => configured,
    };
    let base_url = without_default_port(base_url);
    let bigint = ctx.config.adapter.type_mapping().uses_bigint(spec);
    let json = if bigint {
        "bigintJson"
    } else {
        "HttpResponse.json"
    };
    let mut out = String::new();
    for (index, names) in operation_types.iter().enumerate() {
        let op = names.operation();
        let handler = handler_names_for.declared(naming, index, &op.operation_id);
        handler_names.push(handler.clone());
        let method = op.method.to_ascii_lowercase();
        let http_method = msw_http_method(&method);
        let url = HandlerUrl::new(&base_url, &op.code_path());
        let runtime_url = url.runtime_template();
        let configured_url = url.configured_literal();
        let primary = names
            .success_status()
            .map(|code| (code, &op.responses[code]));
        let success_data_type = names.success_data_type();
        let success_may_be_blob = primary.is_some_and(|(code, _)| names.may_be_blob(code));
        let success_factory = primary.and_then(|(_code, schema)| {
            if matches!(schema, SchemaNode::Unknown { .. }) {
                None
            } else {
                self::success_type(names).map(|t| factory_names.operation(t))
            }
        });

        let success_ty = match success_data_type {
            Some(name) if !matches!(primary.map(|(_, s)| s), Some(SchemaNode::Unknown { .. })) => {
                imported_types.insert(name.to_string());
                name.to_string()
            }
            _ => "unknown".to_string(),
        };
        let status_lit = {
            let mut parts: Vec<&str> = op
                .responses
                .keys()
                .map(String::as_str)
                .filter(|code| is_status_code(code))
                .collect();
            if parts.is_empty() || op.responses.keys().any(|code| !is_status_code(code)) {
                parts.push("number");
            }
            parts.join(" | ")
        };

        let _ = writeln!(
            out,
            "export function {handler}(\n  input?: HandlerInput<{success_ty}, {status_lit}>,\n  options?: HandlerUrlOptions,\n): HttpHandler {{"
        );
        let _ = writeln!(
            out,
            "  return http.{http_method}({runtime_url}, async (info) => {{"
        );
        let _ = writeln!(
            out,
            "    const normalized = normalizeHandlerInput<{success_ty}, {status_lit}>(input);"
        );
        let _ = writeln!(
            out,
            "    if (normalized.delayMs) await delay(normalized.delayMs);"
        );
        let _ = writeln!(out, "    if (isResolver(normalized.data)) {{");
        let _ = writeln!(out, "      return normalized.data(info);");
        let _ = writeln!(out, "    }}");

        if let Some((primary_code, _)) = primary {
            let primary_status = if is_status_code(primary_code) {
                primary_code.to_string()
            } else {
                range_fallback_status(primary_code)
            };
            let _ = writeln!(
                out,
                "    const status = normalized.status ?? {primary_status};"
            );
            let _ = writeln!(out, "    switch (status) {{");
            for (code, type_name, schema) in names.statuses().filter(|(c, _, _)| is_status_code(c))
            {
                let status_num: u16 = code.parse().unwrap_or(200);
                let _ = writeln!(out, "      case {code}: {{");
                if status_num == 204 {
                    let _ = writeln!(
                        out,
                        "        return new HttpResponse(null, {{ status: {status_num} }});"
                    );
                } else if matches!(schema, SchemaNode::Unknown { .. }) {
                    let _ = writeln!(
                        out,
                        "        return {json}(normalized.data ?? null, {{ status: {status_num} }});"
                    );
                } else if code == primary_code && use_faker {
                    if let Some(ref factory) = success_factory {
                        factory_imports.insert(factory.clone());
                        let _ = writeln!(
                            out,
                            "        const body: {type_name} = normalized.data ?? {factory}();"
                        );
                        let _ = writeln!(
                            out,
                            "        return {};",
                            reply(
                                json,
                                "body",
                                "",
                                &format!("{{ status: {status_num} }}"),
                                names.may_be_blob(code)
                            )
                        );
                    } else {
                        let _ = writeln!(
                            out,
                            "        return {};",
                            reply(
                                json,
                                "normalized.data",
                                "",
                                &format!("{{ status: {status_num} }}"),
                                names.may_be_blob(code)
                            )
                        );
                    }
                } else if names.may_be_blob(code) {
                    let _ = writeln!(
                        out,
                        "        const data = normalized.data as {type_name} | undefined;"
                    );
                    let _ = writeln!(
                        out,
                        "        return {};",
                        reply(
                            json,
                            "data",
                            "",
                            &format!("{{ status: {status_num} }}"),
                            true
                        )
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "        return {json}(normalized.data as {type_name} | undefined, {{ status: {status_num} }});"
                    );
                }
                let _ = writeln!(out, "      }}");
            }
            let _ = writeln!(out, "      default: {{");
            let _ = writeln!(
                out,
                "        return {};",
                reply(
                    json,
                    "normalized.data",
                    " ?? null",
                    "{ status: Number(status) }",
                    success_may_be_blob
                )
            );
            let _ = writeln!(out, "      }}");
            let _ = writeln!(out, "    }}");
        } else {
            let _ = writeln!(
                out,
                "    return {json}(normalized.data ?? null, {{ status: normalized.status ?? 200 }});"
            );
        }

        let _ = writeln!(out, "  }});");
        let _ = writeln!(out, "}}");
        out.push('\n');

        let _ = writeln!(out, "{handler}.response = {{");
        for (code, type_name, _) in names.statuses() {
            imported_types.insert(type_name.to_string());
            let status_num: u16 = code.parse().unwrap_or(200);
            let key = response_key(code);
            if !is_status_code(code) {
                let fallback = range_fallback_status(code);
                let _ = writeln!(
                    out,
                    "  {key}: (data: {type_name}, status = {fallback}) => {},",
                    reply(json, "data", "", "{ status }", names.may_be_blob(code))
                );
            } else if status_num == 204 {
                let _ = writeln!(
                    out,
                    "  {code}: (_data?: {type_name}) => new HttpResponse(null, {{ status: {status_num} }}),"
                );
            } else {
                let _ = writeln!(
                    out,
                    "  {code}: (data: {type_name}) => {},",
                    reply(
                        json,
                        "data",
                        "",
                        &format!("{{ status: {status_num} }}"),
                        names.may_be_blob(code)
                    )
                );
            }
        }
        let _ = writeln!(out, "}};");
        if let Some((primary_code, _)) = primary {
            let _ = writeln!(
                out,
                "{handler}.success = {handler}.response[{}];",
                response_key(primary_code)
            );
        }
        for code in op.responses.keys() {
            let access = if is_status_code(code) || !is_identifier_name(code) {
                format!("[{}]", response_key(code))
            } else {
                format!(".{code}")
            };
            let alias = response_alias(naming, &handler, code);
            let _ = writeln!(out, "export const {alias} = {handler}.response{access};");
        }
        let _ = writeln!(out, "{handler}.path = {configured_url};");
        let _ = writeln!(out, "{handler}.method = {} as const;", quote(&method));
        out.push('\n');
    }

    if msw_cfg.handlers && !handler_names.is_empty() {
        let _ = writeln!(
            out,
            "export function createHandlers(options?: HandlerUrlOptions) {{"
        );
        let _ = writeln!(out, "  return [");
        for name in &handler_names {
            let _ = writeln!(out, "    {name}(undefined, options),");
        }
        let _ = writeln!(out, "  ] as const;");
        let _ = writeln!(out, "}}");
        out.push('\n');
        let _ = writeln!(out, "export const handlers = createHandlers();");
        out.push('\n');
    }

    let local = ts_options.local_operation_types(
        naming,
        spec,
        &operation_types,
        imported_types.iter().map(String::as_str),
    )?;
    let imported_types: IndexSet<String> = local
        .imports(
            imported_types
                .iter()
                .map(|name| (name.as_str(), Slot::Reserved)),
        )
        .map(|(name, _)| name)
        .collect();
    out.insert_str(0, &local.source);

    let mut header = String::new();
    let _ = writeln!(header, "import {{ delay, http, HttpResponse }} from 'msw';");
    let _ = writeln!(header, "import type {{ HttpHandler }} from 'msw';");
    if !imported_types.is_empty() {
        let _ = writeln!(header, "import type {{");
        for name in &imported_types {
            let _ = writeln!(header, "  {name},");
        }
        let _ = writeln!(header, "}} from {};", quote(&types_file));
    }
    if !factory_imports.is_empty() {
        let _ = writeln!(header, "import {{");
        for name in &factory_imports {
            let _ = writeln!(header, "  {name},");
        }
        let _ = writeln!(header, "}} from {};", quote(&factories_file));
    }
    header.push('\n');
    header.push_str(PRELUDE);
    header.push('\n');
    if bigint {
        header.push_str(BIGINT_JSON);
        header.push('\n');
    }
    header.push_str(&out);
    Ok(header)
}

const BIGINT_JSON: &str = r#"function bigintJson(body: unknown, init: ResponseInit): Response {
  const rawJSON = (JSON as { rawJSON?: (text: string) => unknown }).rawJSON;
  const text = JSON.stringify(body, (_key, value: unknown) =>
    typeof value === 'bigint' ? (rawJSON ? rawJSON(value.toString()) : value.toString()) : value,
  );
  const headers = new Headers(init.headers);
  if (!headers.has('content-type')) headers.set('content-type', 'application/json');
  return new HttpResponse(text, { ...init, headers });
}
"#;

const PRELUDE: &str = r#"type Resolver = (
  info: Parameters<Parameters<typeof http.get>[1]>[0],
) => Response | Promise<Response>;

type HandlerOptions<TBody, TStatus extends number | string = number> = {
  status?: TStatus;
  data?: TBody | Resolver;
  delayMs?: number;
};

type HandlerUrlOptions = {
  baseURL?: string;
};

type HandlerInput<TBody, TStatus extends number | string = number> =
  | TBody
  | Resolver
  | HandlerOptions<TBody, TStatus>;

function isResolver(value: unknown): value is Resolver {
  return typeof value === 'function';
}

function isHandlerOptions<TBody, TStatus extends number | string>(
  value: object,
): value is HandlerOptions<TBody, TStatus> {
  // Only treat plain option bags as options. Many API bodies have a `status` or
  // `data` field — those must still be returned as the response body.
  if (Array.isArray(value)) return false;
  const keys = Object.keys(value);
  return (
    keys.length > 0 &&
    keys.every((key) => key === 'status' || key === 'data' || key === 'delayMs')
  );
}

function normalizeHandlerInput<TBody, TStatus extends number | string>(
  input?: HandlerInput<TBody, TStatus>,
): HandlerOptions<TBody, TStatus> {
  if (input === undefined) return {};
  if (isResolver(input)) return { data: input };
  if (typeof input === 'object' && input !== null && isHandlerOptions<TBody, TStatus>(input)) {
    return input;
  }
  return { data: input };
}
"#;

fn is_status_code(code: &str) -> bool {
    code.parse::<u16>().is_ok()
}

fn response_key(code: &str) -> String {
    if is_status_code(code) {
        code.to_string()
    } else {
        property_key(code)
    }
}

fn range_fallback_status(code: &str) -> String {
    match code.chars().next() {
        Some(class) if class.is_ascii_digit() => format!("{class}00"),
        _ => "500".to_string(),
    }
}

fn msw_http_method(method: &str) -> &str {
    match method {
        "get" => "get",
        "post" => "post",
        "put" => "put",
        "patch" => "patch",
        "delete" => "delete",
        "options" => "options",
        "head" => "head",
        _ => "all",
    }
}

struct HandlerUrl {
    configured_base: String,
    path: String,
}

impl HandlerUrl {
    fn new(base_url: &str, openapi_path: &str) -> Self {
        let configured_base = match base_url {
            "*" => "*",
            base => base.trim_end_matches('/'),
        };
        Self {
            configured_base: configured_base.to_string(),
            path: openapi_path_to_msw(openapi_path),
        }
    }

    fn configured(&self) -> String {
        format!("{}{}", self.configured_base, self.path)
    }

    fn configured_literal(&self) -> String {
        quote(&self.configured())
    }

    fn runtime_template(&self) -> String {
        format!(
            "`${{options?.baseURL ?? {}}}{}`",
            quote(&self.configured_base),
            template_text(&self.path)
        )
    }
}

fn template_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '`' => out.push_str("\\`"),
            '$' => out.push_str("\\$"),
            c => out.push(c),
        }
    }
    out
}

fn openapi_path_to_msw(path: &str) -> String {
    let path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    let mut out = String::with_capacity(path.len());
    let mut chars = path.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            out.push(':');
            for inner in chars.by_ref() {
                if inner == '}' {
                    break;
                }
                out.push(inner);
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{HandlerUrl, openapi_path_to_msw};

    #[test]
    fn converts_openapi_braces_to_colon_params() {
        assert_eq!(openapi_path_to_msw("/pets/{petId}"), "/pets/:petId");
        assert_eq!(
            openapi_path_to_msw("/tenants/{tenant_id}/members/{member_uuid}/"),
            "/tenants/:tenant_id/members/:member_uuid/"
        );
        assert_eq!(openapi_path_to_msw("pets"), "/pets");
    }

    #[test]
    fn prefixes_wildcard_base_url() {
        assert_eq!(
            HandlerUrl::new("*", "/pet-stores/sub-stores/{parent_path}/").configured(),
            "*/pet-stores/sub-stores/:parent_path/"
        );
    }

    #[test]
    fn an_empty_base_url_leaves_the_relative_path() {
        assert_eq!(HandlerUrl::new("", "/pets").configured(), "/pets");
    }

    #[test]
    fn a_configured_base_url_loses_its_trailing_slash() {
        let url = HandlerUrl::new("https://api.example.com/", "/pets");
        assert_eq!(url.configured(), "https://api.example.com/pets");
        assert_eq!(
            url.runtime_template(),
            "`${options?.baseURL ?? 'https://api.example.com'}/pets`"
        );
    }
}
