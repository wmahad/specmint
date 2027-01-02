use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use specmint::adapter::{
    OperationNode, ParameterLocation, ParameterNode, PrimitiveKind, SchemaMap, SchemaNode,
};
use specmint::error::{Error, Result};
use specmint::naming::{Slot, property_key, quote};
use specmint_plugin_ts::{OperationTypeNames, TsType};

use crate::page_type::{Counter, Types};
use crate::{HookReturnType, success_codes};

const DEFAULT_QUERY_PARAM: &str = "id";

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ParamPath {
    Dotted(String),
    Parts(Vec<String>),
}

impl ParamPath {
    fn parts(&self) -> Vec<String> {
        match self {
            Self::Dotted(path) => path.split('.').map(str::to_string).collect(),
            Self::Parts(parts) => parts.clone(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct InfiniteOptions {
    #[serde(default)]
    pub query_param: Option<String>,
    #[serde(default = "default_initial_page_param")]
    #[schemars(schema_with = "page_param_schema")]
    pub initial_page_param: Value,
    #[serde(default)]
    pub next_param: Option<ParamPath>,
    #[serde(default)]
    pub previous_param: Option<ParamPath>,
    #[serde(default)]
    pub get_next_page_param: Option<String>,
    #[serde(default)]
    pub get_previous_page_param: Option<String>,
}

impl Default for InfiniteOptions {
    fn default() -> Self {
        Self {
            query_param: None,
            initial_page_param: default_initial_page_param(),
            next_param: None,
            previous_param: None,
            get_next_page_param: None,
            get_previous_page_param: None,
        }
    }
}

fn page_param_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            { "type": "string" },
            { "type": "number" },
            { "type": "boolean" },
            { "const": null },
            { "type": "array" },
            { "type": "object" }
        ],
        "default": 0
    })
}

fn default_initial_page_param() -> Value {
    Value::from(0)
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum InfiniteSetting {
    Switch(bool),
    Options(Box<InfiniteOptions>),
}

impl Default for InfiniteSetting {
    fn default() -> Self {
        Self::Switch(false)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Infinite {
    pub query_param: String,
    pub initial_page_param: Value,
    pub next_param: Option<Vec<String>>,
    pub previous_param: Option<Vec<String>>,
    pub get_next_page_param: Option<String>,
    pub get_previous_page_param: Option<String>,
}

impl Infinite {
    pub fn from_setting(plugin: &str, setting: &InfiniteSetting) -> Result<Option<Self>> {
        let options = match setting {
            InfiniteSetting::Switch(false) => return Ok(None),
            InfiniteSetting::Switch(true) => InfiniteOptions::default(),
            InfiniteSetting::Options(options) => options.as_ref().clone(),
        };
        let key = |name: &str| format!("plugins.{plugin}.infinite.{name}");
        let query_param = options
            .query_param
            .unwrap_or_else(|| DEFAULT_QUERY_PARAM.to_string());
        if query_param.is_empty() {
            return Err(Error::config(format!(
                "{} is empty, but it names the query parameter that takes the page",
                key("queryParam")
            )));
        }
        let path = |name: &str, path: Option<ParamPath>| -> Result<Option<Vec<String>>> {
            let Some(path) = path else {
                return Ok(None);
            };
            let parts = path.parts();
            if parts.is_empty() || parts.iter().any(String::is_empty) {
                return Err(Error::config(format!(
                    "{} has an empty segment, but it is a path into the response, such as `meta.next`",
                    key(name)
                )));
            }
            Ok(Some(parts))
        };
        let expression = |name: &str, source: Option<String>| -> Result<Option<String>> {
            match source {
                Some(source) if source.trim().is_empty() => Err(Error::config(format!(
                    "{} is empty, but it is a TypeScript function expression",
                    key(name)
                ))),
                other => Ok(other.map(|source| source.trim().to_string())),
            }
        };
        Ok(Some(Self {
            query_param,
            initial_page_param: options.initial_page_param,
            next_param: path("nextParam", options.next_param)?,
            previous_param: path("previousParam", options.previous_param)?,
            get_next_page_param: expression("getNextPageParam", options.get_next_page_param)?,
            get_previous_page_param: expression(
                "getPreviousPageParam",
                options.get_previous_page_param,
            )?,
        }))
    }

    pub fn counts_pages(&self) -> bool {
        self.get_next_page_param.is_none() && self.next_param.is_none()
    }

    pub fn page_parameter<'o>(&self, operation: &'o OperationNode) -> Option<&'o ParameterNode> {
        operation.parameters.iter().find(|parameter| {
            parameter.location == ParameterLocation::Query
                && parameter.name.trim_end_matches('?') == self.query_param
        })
    }

    fn read_next_param(&self) -> Option<&Vec<String>> {
        self.next_param
            .as_ref()
            .filter(|_| self.get_next_page_param.is_none())
    }

    fn read_previous_param(&self) -> Option<&Vec<String>> {
        self.previous_param
            .as_ref()
            .filter(|_| self.get_previous_page_param.is_none())
    }

    pub fn ignored_paths(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        [
            (
                "nextParam",
                "getNextPageParam",
                self.next_param.is_some() && self.get_next_page_param.is_some(),
            ),
            (
                "previousParam",
                "getPreviousPageParam",
                self.previous_param.is_some() && self.get_previous_page_param.is_some(),
            ),
        ]
        .into_iter()
        .filter(|(_, _, ignored)| *ignored)
        .map(|(path, function, _)| (path, function))
    }

    fn initial_literal(&self) -> String {
        match &self.initial_page_param {
            Value::String(value) => quote(value),
            other => other.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paging {
    pub parameter: String,
    pub page_param_type: String,
    pub initial_page_param: String,
    pub get_next_page_param: String,
    pub get_previous_page_param: Option<String>,
    pub value_import: Option<(String, Slot)>,
    omits_null: bool,
}

impl Paging {
    pub fn page_value(&self) -> String {
        let value = if self.omits_null {
            "pageParam ?? undefined"
        } else {
            "pageParam"
        };
        format!("{}: {value}", property_key(&self.parameter))
    }

    pub fn options(&self) -> Vec<String> {
        let mut options = vec![
            format!("initialPageParam: {}", self.initial_page_param),
            format!("getNextPageParam: {}", self.get_next_page_param),
        ];
        if let Some(previous) = &self.get_previous_page_param {
            options.push(format!("getPreviousPageParam: {previous}"));
        }
        options
    }
}

pub(crate) struct PagingInput<'s> {
    pub plugin: &'s str,
    pub infinite: &'s Infinite,
    pub types: Types<'s>,
    pub schemas: &'s SchemaMap,
    pub names: &'s OperationTypeNames<'s>,
    pub return_type: HookReturnType,
}

impl PagingInput<'_> {
    pub fn resolve(&self) -> Option<std::result::Result<Paging, String>> {
        let parameter = self.infinite.page_parameter(self.names.operation())?;
        Some(self.paging(parameter))
    }

    fn parameter_type(&self, parameter: &ParameterNode) -> TsType {
        self.names
            .parameter_type(ParameterLocation::Query, parameter, &self.types.names)
            .ok()
            .flatten()
            .unwrap_or(TsType::Keyword("unknown"))
    }

    fn paging(&self, parameter: &ParameterNode) -> std::result::Result<Paging, String> {
        let infinite = self.infinite;
        let key = |name: &str| format!("plugins.{}.infinite.{name}", self.plugin);
        let name = &parameter.name;
        let target = self.parameter_type(parameter);
        let described = self.types.describe(&target);
        let initial = &infinite.initial_page_param;
        let configured = infinite.initial_literal();
        let refused = || {
            format!(
                "its `{name}` query parameter is {described}, which {} `{configured}` is not",
                key("initialPageParam"),
            )
        };
        let counter = self.types.counter(&target);
        let mut value_import = None;
        let initial_page_param = match initial {
            Value::Null => configured.clone(),
            Value::Number(number)
                if counter == Some(Counter::Bigint) && (number.is_i64() || number.is_u64()) =>
            {
                Counter::Bigint.literal(number)
            }
            Value::Number(number)
                if !(number.is_i64() || number.is_u64())
                    && is_integer(&parameter.schema, self.schemas) =>
            {
                return Err(refused());
            }
            value if self.types.accepts(value, &target) => configured.clone(),
            value => {
                let Some(member) = self.types.member(value, &target) else {
                    return Err(refused());
                };
                let slot = match &member.schema {
                    Some(schema) => Slot::Schema(schema.clone()),
                    None => self
                        .names
                        .parameter_enum(ParameterLocation::Query, name)
                        .map_or(Slot::Reserved, |type_name| type_name.slot.clone()),
                };
                value_import = Some((member.type_name.clone(), slot));
                member.expression
            }
        };
        let counter = if infinite.counts_pages() {
            let Some(counter) = counter else {
                return Err(format!(
                    "the default infinite page params count pages, but its `{name}` query parameter is {described}; set {} or {}",
                    key("nextParam"),
                    key("getNextPageParam")
                ));
            };
            if !initial.is_number() {
                return Err(format!(
                    "the default infinite page params count pages from {}, which is `{configured}`, not a number",
                    key("initialPageParam"),
                ));
            }
            Some(counter)
        } else {
            None
        };
        let nullable = initial.is_null();
        if parameter.required && nullable && !self.types.holds_null(&target) {
            let problem = format!(
                "its `{name}` query parameter is required, so no page can be asked for without it"
            );
            return Err(if self.types.fits_no_json(&target) {
                format!(
                    "{problem}, and {} cannot hold {described}",
                    key("initialPageParam")
                )
            } else {
                format!("{problem}; set {} to a value", key("initialPageParam"))
            });
        }
        if nullable && !parameter.required && self.types.holds_only_null(&target) {
            return Err(format!(
                "its `{name}` query parameter can hold no value but null"
            ));
        }
        for (option, path) in [
            ("nextParam", infinite.read_next_param()),
            ("previousParam", infinite.read_previous_param()),
        ] {
            let Some(path) = path else {
                continue;
            };
            if let Err(problem) = self.check_path(path, &target) {
                return Err(format!("{} `{}` {problem}", key(option), path.join(".")));
            }
        }
        let page = |root: &str| match self.return_type {
            HookReturnType::Data => root.to_string(),
            HookReturnType::Full => format!("{root}.data"),
        };
        let one = match counter {
            Some(Counter::Bigint) => "BigInt(1)",
            _ => "1",
        };
        let get_next_page_param = match (&infinite.get_next_page_param, &infinite.next_param) {
            (Some(source), _) => source.clone(),
            (None, Some(path)) => format!("(lastPage) => {}", accessor(&page("lastPage"), path)),
            (None, None) => {
                let last = page("lastPage");
                format!(
                    "(lastPage, _allPages, lastPageParam) => Array.isArray({last}) && {last}.length === 0 ? undefined : lastPageParam + {one}"
                )
            }
        };
        let get_previous_page_param = match (
            &infinite.get_previous_page_param,
            &infinite.previous_param,
        ) {
            (Some(source), _) => Some(source.clone()),
            (None, Some(path)) => Some(format!(
                "(firstPage) => {}",
                accessor(&page("firstPage"), path)
            )),
            (None, None) if infinite.counts_pages() => Some(format!(
                "(_firstPage, _allPages, firstPageParam) => firstPageParam <= {initial_page_param} ? undefined : firstPageParam - {one}"
            )),
            (None, None) => None,
        };
        let base = format!(
            "NonNullable<NonNullable<{}['query']>[{}]>",
            self.names.options(),
            quote(name)
        );
        Ok(Paging {
            parameter: name.clone(),
            page_param_type: if nullable {
                format!("{base} | null")
            } else {
                base
            },
            initial_page_param,
            get_next_page_param,
            get_previous_page_param,
            value_import,
            omits_null: nullable && !parameter.required,
        })
    }

    fn data_type(&self, code: &str) -> TsType {
        if matches!(code, "204" | "205") {
            return TsType::Keyword("undefined");
        }
        let members = self
            .names
            .response_members(code, &self.types.names)
            .unwrap_or_default();
        TsType::Union(members.into_iter().map(|(_, ty)| ty).collect())
    }

    fn check_path(&self, path: &[String], target: &TsType) -> std::result::Result<(), String> {
        let operation = self.names.operation();
        let codes = success_codes(&operation.responses);
        if codes.is_empty() {
            return Err(
                "reads the response, but the operation declares no success response".to_string(),
            );
        }
        let bodies: Vec<(&String, TsType)> = codes
            .into_iter()
            .map(|code| (code, self.data_type(code)))
            .collect();
        if bodies.iter().any(|(_, body)| self.types.is_any(body)) {
            return Ok(());
        }
        let no_content = || {
            "reads the response, but the operation's success response has no content".to_string()
        };
        let mut present = bodies
            .iter()
            .filter(|(_, body)| !matches!(body, TsType::Keyword("undefined")))
            .peekable();
        if present.peek().is_none() {
            return Err(no_content());
        }
        for (code, body) in present {
            let Some(leaf) = self.types.leaf(body, path) else {
                return Err(match operation.response_content.get(*code) {
                    None if self.reads_no_content() => no_content(),
                    None => "reads the response, but a success response has no content".to_string(),
                    Some(contents) if contents.iter().all(|content| content.schema.is_none()) => {
                        "reads the response, but a success response has no schema".to_string()
                    }
                    Some(_) => "is not in its response".to_string(),
                });
            };
            if !self.types.fits(&leaf, target) {
                let found = self.types.describe(&leaf);
                let wanted = self.types.describe(target);
                return Err(if found == wanted {
                    format!(
                        "is {found} in its response that the page query parameter does not accept"
                    )
                } else {
                    format!("is {found} in its response, but the page query parameter is {wanted}")
                });
            }
        }
        Ok(())
    }

    pub fn counts_past_the_end(&self) -> bool {
        let operation = self.names.operation();
        success_codes(&operation.responses)
            .into_iter()
            .filter(|code| operation.response_content.contains_key(*code))
            .any(|code| !self.types.is_list(&self.data_type(code)))
    }

    pub fn reads_no_content(&self) -> bool {
        let operation = self.names.operation();
        success_codes(&operation.responses)
            .into_iter()
            .all(|code| !operation.response_content.contains_key(code))
    }
}

fn is_integer(schema: &SchemaNode, schemas: &SchemaMap) -> bool {
    let mut current = schema;
    for _ in 0..=schemas.len() {
        match current {
            SchemaNode::Ref { name } => match schemas.get(name) {
                Some(next) => current = next,
                None => return false,
            },
            SchemaNode::Primitive { primitive, .. } => {
                return *primitive == PrimitiveKind::Integer;
            }
            _ => return false,
        }
    }
    false
}

fn accessor(root: &str, path: &[String]) -> String {
    let mut out = root.to_string();
    for part in path {
        out.push_str("?.[");
        out.push_str(&quote(part));
        out.push(']');
    }
    out
}
