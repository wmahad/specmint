use std::fmt::Write as _;
use std::path::PathBuf;

use indexmap::IndexSet;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::examples::Typing;
use crate::responses::ExampleBody;
use specmint::adapter::without_default_port;
use specmint::adapter::{ParsedSpec, SchemaMap, SchemaNode};
use specmint::config::{
    AffixNamingPatch, AffixNamingRule, CaseStyle, Config, OverrideKind, PluginOutput,
};
use specmint::error::Result;
use specmint::naming::{
    AffixNames, AffixOverride, Declaration, Naming, Scope, Slot, apply_affix_rule_with_suffix,
    is_identifier_name, property_key, quote,
};
use specmint::plugin::{ActiveDependency, OutputFile, Plugin, PluginContext};
use specmint::write::check_file_path;

mod examples;
mod responses;
use specmint_plugin_faker::FakerOptions;
use specmint_plugin_ts::{
    EnumStyle, OperationTypeNames, OperationTypes, OptionalType, TsOptions, TypeName,
};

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

const PRELUDE_NAMES: [&str; 19] = [
    "Array",
    "bigintJson",
    "bigintText",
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
        let options: Self = config.plugins.section_or_default(MswPlugin.name())?;
        check_file_path(MswPlugin.name(), &options.output.path)?;
        Ok(options)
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
            let declaration = Declaration::new(scope.clone(), name, slot);
            let shared = matches!(declaration.slot, Slot::Schema(_));
            if !shared || !declarations.contains(&declaration) {
                declarations.push(declaration);
            }
        };
        for name in PRELUDE_NAMES {
            declare(name.to_string(), Slot::Reserved);
        }
        if options.handlers && !ctx.spec.operations.is_empty() {
            declare("createHandlers".to_string(), Slot::Reserved);
            declare("handlers".to_string(), Slot::Reserved);
        }
        let ts = TsOptions::from_config(ctx.config)?;
        let operation_types = OperationTypes::new(ctx.naming, ctx.spec)
            .in_namespace(ts.type_namespace(|| Ok(Vec::new()))?);
        let local = ts.local_operation_types(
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

    fn warnings(&self, ctx: &PluginContext<'_>, _selected: &[&str]) -> Result<Vec<String>> {
        let use_faker = MswOptions::from_config(ctx.config)?.parser == MswParser::Faker;
        let operation_types = OperationTypes::new(ctx.naming, ctx.spec);
        let typing = typing(ctx.config, ctx.spec, &TsOptions::from_config(ctx.config)?);
        let typing = &typing;
        Ok(operation_types
            .iter()
            .flat_map(|names| {
                names
                    .statuses()
                    .flat_map(move |(code, _, schema)| {
                        plan_status(names, code, schema, &ctx.spec.schemas, use_faker, typing)
                            .0
                            .warnings
                    })
                    .collect::<Vec<_>>()
            })
            .collect())
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        let options = MswOptions::from_config(ctx.config)?;
        let namespace =
            TsOptions::from_config(ctx.config)?.type_namespace(|| self.declared_names(ctx))?;
        let body = render_msw(ctx, &options, namespace)?;
        Ok(vec![OutputFile {
            relative_path: PathBuf::from(options.output.path),
            contents: body,
        }])
    }
}

fn plan_status<'t>(
    names: &'t OperationTypeNames<'_>,
    code: &str,
    schema: &SchemaNode,
    schemas: &SchemaMap,
    use_faker: bool,
    typing: &Typing,
) -> (responses::Planned, Option<&'t TypeName>) {
    let factory_type = success_type(names).filter(|_| {
        use_faker
            && names.success_status() == Some(code)
            && !matches!(schema, SchemaNode::Unknown { .. })
    });
    let fallback = if factory_type.is_some() {
        "falls back to faker data"
    } else {
        "falls back to the data it is given"
    };
    let mut planned = responses::plan(names.operation(), code, schema, schemas, fallback, typing);
    if names.may_be_blob(code) {
        planned.plan.accept_blob();
    }
    (planned, factory_type)
}

fn typing(config: &Config, spec: &ParsedSpec, ts: &TsOptions) -> Typing {
    Typing {
        ts_enums: matches!(
            ts.enum_options.style,
            EnumStyle::Enum | EnumStyle::ConstEnum
        ) || ts
            .overrides
            .iter()
            .any(|entry| entry.enum_options.is_some()),
        required_keys: ts.optional_type == OptionalType::Undefined,
        mapping: config.adapter.type_mapping(),
        bigint: config.adapter.type_mapping().uses_bigint(spec),
    }
}

fn typed_example(literal: &str, asserted: bool, type_name: &str) -> String {
    if asserted {
        format!("({literal} as {type_name})")
    } else {
        literal.to_string()
    }
}

fn render_msw(
    ctx: &PluginContext<'_>,
    msw_cfg: &MswOptions,
    namespace: Option<String>,
) -> Result<String> {
    let spec = ctx.spec;
    let naming = ctx.naming;
    let use_faker = msw_cfg.parser == MswParser::Faker;
    let ts_options = TsOptions::from_config(ctx.config)?;
    let types_file = ts_options.import_path(&ctx.config.output, &msw_cfg.output.path);
    let factories = FakerOptions::from_config(ctx.config)?;
    let factories_file = factories.import_path(&ctx.config.output, &msw_cfg.output.path);
    let factory_names = factories.names()?;
    let typing = typing(ctx.config, ctx.spec, &ts_options);
    let handler_names_for = msw_cfg.handler_names()?;

    let mut imported_types: IndexSet<String> = IndexSet::new();
    let mut factory_imports: IndexSet<String> = IndexSet::new();
    let mut handler_names: Vec<String> = Vec::new();

    let operation_types = OperationTypes::new(naming, spec).in_namespace(namespace);
    if operation_types.iter().next().is_none() {
        return Ok(String::new());
    }

    let base_url = match (msw_cfg.base_url.as_str(), &spec.base_url) {
        ("*", Some(server)) => server.as_str(),
        (configured, _) => configured,
    };
    let base_url = without_default_port(base_url);
    let json = if typing.bigint {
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
        let success_ty = match success_data_type {
            Some(name) if !matches!(primary.map(|(_, s)| s), Some(SchemaNode::Unknown { .. })) => {
                imported_types.insert(name.to_string());
                name.to_string()
            }
            _ => "unknown".to_string(),
        };
        let data_is_unknown = success_ty == "unknown"
            || op.responses.iter().any(|(code, schema)| {
                code.starts_with('2') && responses::types_as_unknown(schema, &spec.schemas)
            });
        let passed_data = if data_is_unknown && !typing.bigint {
            "(normalized.data ?? null) as Parameters<typeof HttpResponse.json>[0]"
        } else {
            "normalized.data ?? null"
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

        let primary_code = primary.map(|(code, _)| code);
        if !op.responses.is_empty() {
            let primary_status = match primary_code {
                Some(code) if !is_status_code(code) => range_fallback_status(code),
                Some(code) => code.to_string(),
                None => "200".to_string(),
            };
            let _ = writeln!(
                out,
                "    const status = normalized.status ?? {primary_status};"
            );
            let _ = writeln!(out, "    switch (status) {{");
            for (code, type_name, schema) in names.statuses().filter(|(c, _, _)| is_status_code(c))
            {
                let status_num: u16 = code.parse().unwrap_or(200);
                let primary_case = Some(code) == primary_code;
                let (planned, factory_type) =
                    plan_status(names, code, schema, &spec.schemas, use_faker, &typing);
                let plan = planned.plan;
                let status = status_num.to_string();
                let _ = writeln!(out, "      case {code}: {{");
                if status_num == 204 {
                    let _ = writeln!(out, "        return {};", plan.empty(&status));
                    let _ = writeln!(out, "      }}");
                    continue;
                }
                let unknown = matches!(schema, SchemaNode::Unknown { .. });
                let typed = (primary_case && !unknown) || (unknown && plan.sends_json());
                let given = GivenData::new((!typed).then_some(type_name));
                let fallback = match (&plan.example, factory_type) {
                    (Some(ExampleBody::Literal(literal)), _) => {
                        write_literal_return(&mut out, &plan, &given, literal, &status);
                        let _ = writeln!(out, "      }}");
                        continue;
                    }
                    (Some(ExampleBody::Typed { literal, asserted }), _) => {
                        Some(typed_example(literal, *asserted, type_name))
                    }
                    (None, Some(factory_type)) => {
                        let factory = factory_names.operation(factory_type);
                        factory_imports.insert(factory.clone());
                        Some(format!("{factory}()"))
                    }
                    (None, None) if unknown && plan.sends_json() => Some("null".to_string()),
                    (None, None) => None,
                };
                let annotation = (!unknown).then_some(type_name);
                write_body(&mut out, &given, fallback.as_deref(), annotation);
                let _ = writeln!(out, "        return {};", plan.send("body", &status));
                let _ = writeln!(out, "      }}");
            }
            let _ = writeln!(out, "      default: {{");
            for (code, type_name, schema) in names.statuses() {
                let Some(class) = range_class(code) else {
                    continue;
                };
                if !op.response_headers.contains_key(code) {
                    continue;
                }
                let plan = plan_status(names, code, schema, &spec.schemas, false, &typing)
                    .0
                    .plan;
                let given = GivenData::new(Some(type_name));
                let _ = writeln!(
                    out,
                    "        if (Math.floor(Number(status) / 100) === {class}) {{"
                );
                let _ = writeln!(out, "          const ranged = {};", given.expression);
                let _ = writeln!(
                    out,
                    "          return {};",
                    plan.send("ranged", "Number(status)")
                );
                let _ = writeln!(out, "        }}");
            }
            match names.statuses().find(|(code, _, _)| *code == "default") {
                Some((code, type_name, schema)) => {
                    let plan = plan_status(names, code, schema, &spec.schemas, false, &typing)
                        .0
                        .plan;
                    let given = GivenData::new(Some(type_name));
                    if let Some(ExampleBody::Literal(literal)) = &plan.example {
                        write_literal_return(&mut out, &plan, &given, literal, "Number(status)");
                    } else {
                        let (annotation, fallback) = match &plan.example {
                            Some(ExampleBody::Typed { literal, asserted }) => (
                                Some(type_name),
                                Some(typed_example(literal, *asserted, type_name)),
                            ),
                            _ => (None, plan.sends_json().then(|| "null".to_string())),
                        };
                        write_body(&mut out, &given, fallback.as_deref(), annotation);
                        let _ = writeln!(
                            out,
                            "        return {};",
                            plan.send("body", "Number(status)")
                        );
                    }
                }
                None => {
                    let json = format!("{json}({passed_data}, {{ status: Number(status) }})");
                    let reply = if primary_code.is_some_and(|code| names.may_be_blob(code)) {
                        format!(
                            "normalized.data instanceof Blob ? new HttpResponse(normalized.data, {{ status: Number(status) }}) : {json}"
                        )
                    } else {
                        json
                    };
                    let _ = writeln!(out, "        return {reply};");
                }
            }
            let _ = writeln!(out, "      }}");
            let _ = writeln!(out, "    }}");
        } else {
            let _ = writeln!(
                out,
                "    return {json}({passed_data}, {{ status: normalized.status ?? 200 }});"
            );
        }

        let _ = writeln!(out, "  }});");
        let _ = writeln!(out, "}}");
        out.push('\n');

        let _ = writeln!(out, "{handler}.response = {{");
        for (code, type_name, schema) in names.statuses() {
            imported_types.insert(type_name.to_string());
            let status_num: u16 = code.parse().unwrap_or(200);
            let key = response_key(code);
            let plan = plan_status(names, code, schema, &spec.schemas, false, &typing)
                .0
                .plan;
            if !is_status_code(code) {
                let fallback = range_fallback_status(code);
                let _ = writeln!(
                    out,
                    "  {key}: (data: {type_name}, status = {fallback}) => {},",
                    plan.send("data", "status")
                );
            } else if status_num == 204 {
                let _ = writeln!(
                    out,
                    "  {code}: (_data?: {type_name}) => {},",
                    plan.empty(code)
                );
            } else {
                let _ = writeln!(
                    out,
                    "  {code}: (data: {type_name}) => {},",
                    plan.send("data", code)
                );
            }
        }
        let _ = writeln!(out, "}};");
        if let Some(primary_code) = primary_code {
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
    let used = || {
        imported_types
            .iter()
            .map(|name| (name.as_str(), Slot::Reserved))
    };
    let named: IndexSet<String> = local.imports(used()).map(|(name, _)| name).collect();
    out.insert_str(0, &local.source);

    let mut header = String::new();
    let _ = writeln!(header, "import {{ delay, http, HttpResponse }} from 'msw';");
    let _ = writeln!(header, "import type {{ HttpHandler }} from 'msw';");
    if !named.is_empty() {
        let _ = writeln!(header, "import type {{");
        for name in &named {
            let _ = writeln!(header, "  {name},");
        }
        let _ = writeln!(header, "}} from {};", quote(&types_file));
    }
    if let Some(namespace) = local.namespace(used()) {
        let _ = writeln!(
            header,
            "import type * as {namespace} from {};",
            quote(&types_file)
        );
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
    if typing.bigint {
        header.push_str(BIGINT_JSON);
        header.push('\n');
    }
    header.push_str(&out);
    Ok(header)
}

struct GivenData {
    expression: String,
    is_cast: bool,
}

impl GivenData {
    fn new(cast_to: Option<&str>) -> Self {
        Self {
            expression: match cast_to {
                Some(type_name) => format!("normalized.data as {type_name} | undefined"),
                None => "normalized.data".to_string(),
            },
            is_cast: cast_to.is_some(),
        }
    }

    fn operand(&self) -> String {
        if self.is_cast {
            format!("({})", self.expression)
        } else {
            self.expression.clone()
        }
    }
}

fn write_body(
    out: &mut String,
    given: &GivenData,
    fallback: Option<&str>,
    annotation: Option<&str>,
) {
    let annotation = annotation.map_or(String::new(), |name| format!(": {name}"));
    let _ = match fallback {
        Some(fallback) => writeln!(
            out,
            "        const body{annotation} = {} ?? {fallback};",
            given.operand()
        ),
        None => writeln!(out, "        const body = {};", given.expression),
    };
}

fn range_class(code: &str) -> Option<char> {
    let class = code.strip_suffix("XX")?.chars().next()?;
    class.is_ascii_digit().then_some(class)
}

fn write_literal_return(
    out: &mut String,
    plan: &responses::ResponsePlan,
    given: &GivenData,
    literal: &str,
    status: &str,
) {
    let _ = writeln!(out, "        const body = {};", given.expression);
    let _ = writeln!(
        out,
        "        return body === undefined ? {} : {};",
        plan.send_literal(literal, status),
        plan.send("body", status)
    );
}

const BIGINT_JSON: &str = r#"function bigintText(body: unknown): string {
  const rawJSON = (JSON as { rawJSON?: (text: string) => unknown }).rawJSON;
  return JSON.stringify(body, (_key, value: unknown) =>
    typeof value === 'bigint' ? (rawJSON ? rawJSON(value.toString()) : value.toString()) : value,
  );
}

function bigintJson(body: unknown, init: ResponseInit): Response {
  const headers = new Headers(init.headers);
  if (!headers.has('content-type')) headers.set('content-type', 'application/json');
  return new HttpResponse(bigintText(body), { ...init, headers });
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
