use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use specmint::adapter::{
    EnumValue, OperationNode, ParameterLocation, ParameterNode, PrimitiveKind, SchemaMap,
    SchemaNode,
};
use specmint::error::{Error, Result};
use specmint::naming::{property_key, quote};

use crate::HookReturnType;

const DEFAULT_QUERY_PARAM: &str = "id";

const MAX_REF_DEPTH: usize = 64;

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
    nullable: bool,
}

impl Paging {
    pub fn page_value(&self) -> String {
        let value = if self.nullable {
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

pub struct PagingInput<'s> {
    pub plugin: &'s str,
    pub infinite: &'s Infinite,
    pub schemas: &'s SchemaMap,
    pub options_type: &'s str,
    pub return_type: HookReturnType,
}

impl PagingInput<'_> {
    pub fn resolve(
        &self,
        operation: &OperationNode,
    ) -> Option<std::result::Result<Paging, String>> {
        let parameter = self.infinite.page_parameter(operation)?;
        Some(self.paging(operation, parameter))
    }

    fn paging(
        &self,
        operation: &OperationNode,
        parameter: &ParameterNode,
    ) -> std::result::Result<Paging, String> {
        let infinite = self.infinite;
        let key = |name: &str| format!("plugins.{}.infinite.{name}", self.plugin);
        let name = &parameter.name;
        let schema = resolve(&parameter.schema, self.schemas);
        let initial = &infinite.initial_page_param;
        if !fits(initial, schema, self.schemas) {
            return Err(format!(
                "its `{name}` query parameter is {}, which {} `{}` is not",
                describe(schema),
                key("initialPageParam"),
                infinite.initial_literal()
            ));
        }
        if infinite.counts_pages() {
            if !is_number(schema) {
                return Err(format!(
                    "the default infinite page params count pages, but its `{name}` query parameter is {}; set {} or {}",
                    describe(schema),
                    key("nextParam"),
                    key("getNextPageParam")
                ));
            }
            if !initial.is_number() {
                return Err(format!(
                    "the default infinite page params count pages from {}, which is `{}`, not a number",
                    key("initialPageParam"),
                    infinite.initial_literal()
                ));
            }
        }
        let bodies = success_bodies(operation);
        for (option, path) in [
            ("nextParam", &infinite.next_param),
            ("previousParam", &infinite.previous_param),
        ] {
            let Some(path) = path else {
                continue;
            };
            if let Err(problem) = self.check_path(&bodies, path, schema) {
                return Err(format!("{} `{}` {problem}", key(option), path.join(".")));
            }
        }
        let page = |root: &str| match self.return_type {
            HookReturnType::Data => root.to_string(),
            HookReturnType::Full => format!("{root}.data"),
        };
        let initial_literal = infinite.initial_literal();
        let get_next_page_param = match (&infinite.get_next_page_param, &infinite.next_param) {
            (Some(source), _) => source.clone(),
            (None, Some(path)) => format!("(lastPage) => {}", accessor(&page("lastPage"), path)),
            (None, None) => {
                let last = page("lastPage");
                format!(
                    "(lastPage, _allPages, lastPageParam) => Array.isArray({last}) && {last}.length === 0 ? undefined : lastPageParam + 1"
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
                "(_firstPage, _allPages, firstPageParam) => firstPageParam <= {initial_literal} ? undefined : firstPageParam - 1"
            )),
            (None, None) => None,
        };
        let nullable = initial.is_null();
        let base = format!(
            "NonNullable<NonNullable<{}['query']>[{}]>",
            self.options_type,
            quote(name)
        );
        Ok(Paging {
            parameter: name.clone(),
            page_param_type: if nullable {
                format!("{base} | null")
            } else {
                base
            },
            initial_page_param: initial_literal,
            get_next_page_param,
            get_previous_page_param,
            nullable,
        })
    }

    fn check_path(
        &self,
        bodies: &[Option<&SchemaNode>],
        path: &[String],
        parameter: &SchemaNode,
    ) -> std::result::Result<(), String> {
        if bodies.is_empty() {
            return Err(
                "reads the response, but the operation declares no success response".to_string(),
            );
        }
        for body in bodies {
            let Some(body) = body else {
                return Err("reads the response, but a success response has no schema".to_string());
            };
            let leaves = walk(body, path, self.schemas, 0)
                .ok_or_else(|| "is not in its response".to_string())?;
            if let Some(leaf) = leaves
                .into_iter()
                .find(|leaf| clashes(leaf, parameter, self.schemas))
            {
                return Err(format!(
                    "is {} in its response, but the page query parameter is {}",
                    describe(resolve(leaf, self.schemas)),
                    describe(parameter)
                ));
            }
        }
        Ok(())
    }
}

pub fn counts_past_the_end(operation: &OperationNode, schemas: &SchemaMap) -> bool {
    success_bodies(operation).into_iter().flatten().any(|body| {
        let mut schema = resolve(body, schemas);
        while let SchemaNode::AllOf { items, .. } = schema {
            match items.as_slice() {
                [only] => schema = resolve(only, schemas),
                _ => break,
            }
        }
        !matches!(
            schema,
            SchemaNode::Array { .. } | SchemaNode::Unknown { .. }
        )
    })
}

fn success_bodies(operation: &OperationNode) -> Vec<Option<&SchemaNode>> {
    let success: Vec<&String> = operation
        .responses
        .keys()
        .filter(|code| code.starts_with('2'))
        .collect();
    let codes = if success.is_empty() {
        operation
            .responses
            .keys()
            .filter(|code| code.as_str() == "default")
            .collect()
    } else {
        success
    };
    codes
        .into_iter()
        .flat_map(|code| match operation.response_content.get(code) {
            Some(contents) if !contents.is_empty() => contents
                .iter()
                .map(|content| content.schema.as_ref())
                .collect::<Vec<_>>(),
            _ => vec![operation.responses.get(code)],
        })
        .collect()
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

fn resolve<'s>(schema: &'s SchemaNode, schemas: &'s SchemaMap) -> &'s SchemaNode {
    let mut current = schema;
    for _ in 0..MAX_REF_DEPTH {
        match current {
            SchemaNode::Ref { name } => match schemas.get(name) {
                Some(next) => current = next,
                None => return current,
            },
            _ => return current,
        }
    }
    current
}

fn walk<'s>(
    schema: &'s SchemaNode,
    path: &[String],
    schemas: &'s SchemaMap,
    depth: usize,
) -> Option<Vec<&'s SchemaNode>> {
    if depth > MAX_REF_DEPTH {
        return None;
    }
    let schema = resolve(schema, schemas);
    let Some((first, rest)) = path.split_first() else {
        return Some(vec![schema]);
    };
    match schema {
        SchemaNode::Unknown { .. } => Some(Vec::new()),
        SchemaNode::Object {
            properties,
            additional_properties,
            ..
        } => {
            let next = properties.get(first).or(additional_properties.as_deref())?;
            walk(next, rest, schemas, depth + 1)
        }
        SchemaNode::AllOf { items, .. } => {
            let found: Vec<Vec<&SchemaNode>> = items
                .iter()
                .filter_map(|item| walk(item, path, schemas, depth + 1))
                .collect();
            if found.is_empty() {
                None
            } else {
                Some(found.into_iter().flatten().collect())
            }
        }
        SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
            let mut leaves = Vec::new();
            for item in items {
                if matches!(
                    resolve(item, schemas),
                    SchemaNode::Primitive {
                        primitive: PrimitiveKind::Null,
                        ..
                    }
                ) {
                    continue;
                }
                leaves.extend(walk(item, path, schemas, depth + 1)?);
            }
            Some(leaves)
        }
        _ => None,
    }
}

#[derive(PartialEq, Eq)]
enum Kind {
    Number,
    String,
    Boolean,
}

fn kind(schema: &SchemaNode) -> Option<Kind> {
    match schema {
        SchemaNode::Primitive { primitive, .. } => match primitive {
            PrimitiveKind::Integer | PrimitiveKind::Number => Some(Kind::Number),
            PrimitiveKind::String => Some(Kind::String),
            PrimitiveKind::Boolean => Some(Kind::Boolean),
            PrimitiveKind::Null => None,
        },
        SchemaNode::Enum { values, .. } => {
            let mut kinds = values.iter().filter_map(|value| match value {
                EnumValue::Number(_) => Some(Kind::Number),
                EnumValue::String(_) => Some(Kind::String),
                EnumValue::Bool(_) => Some(Kind::Boolean),
                EnumValue::Null => None,
            });
            let first = kinds.next()?;
            kinds.all(|other| other == first).then_some(first)
        }
        _ => None,
    }
}

fn clashes(leaf: &SchemaNode, parameter: &SchemaNode, schemas: &SchemaMap) -> bool {
    match (kind(resolve(leaf, schemas)), kind(parameter)) {
        (Some(leaf), Some(parameter)) => leaf != parameter,
        _ => false,
    }
}

fn is_number(schema: &SchemaNode) -> bool {
    matches!(
        schema,
        SchemaNode::Primitive {
            primitive: PrimitiveKind::Integer | PrimitiveKind::Number,
            ..
        }
    )
}

fn fits(value: &Value, schema: &SchemaNode, schemas: &SchemaMap) -> bool {
    match schema {
        SchemaNode::Unknown { .. } => true,
        SchemaNode::Ref { .. } => match resolve(schema, schemas) {
            SchemaNode::Ref { .. } => true,
            resolved => fits(value, resolved, schemas),
        },
        SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => items
            .iter()
            .any(|item| fits(value, resolve(item, schemas), schemas)),
        SchemaNode::AllOf { items, .. } => items
            .iter()
            .all(|item| fits(value, resolve(item, schemas), schemas)),
        SchemaNode::Enum { values, .. } => {
            value.is_null()
                || values.iter().any(|allowed| match (allowed, value) {
                    (EnumValue::String(allowed), Value::String(value)) => allowed == value,
                    (EnumValue::Number(allowed), Value::Number(value)) => {
                        value.as_f64() == Some(*allowed)
                    }
                    (EnumValue::Bool(allowed), Value::Bool(value)) => allowed == value,
                    _ => false,
                })
        }
        SchemaNode::Primitive { primitive, .. } => match (primitive, value) {
            (_, Value::Null) => true,
            (PrimitiveKind::Integer, Value::Number(number)) => number.is_i64() || number.is_u64(),
            (PrimitiveKind::Number, Value::Number(_)) => true,
            (PrimitiveKind::String, Value::String(_)) => true,
            (PrimitiveKind::Boolean, Value::Bool(_)) => true,
            _ => false,
        },
        SchemaNode::Array { .. } => matches!(value, Value::Array(_) | Value::Null),
        SchemaNode::Object { .. } => matches!(value, Value::Object(_) | Value::Null),
    }
}

fn describe(schema: &SchemaNode) -> &'static str {
    match schema {
        SchemaNode::Primitive { primitive, .. } => match primitive {
            PrimitiveKind::Integer => "an integer",
            PrimitiveKind::Number => "a number",
            PrimitiveKind::String => "a string",
            PrimitiveKind::Boolean => "a boolean",
            PrimitiveKind::Null => "null",
        },
        SchemaNode::Enum { .. } => "an enum",
        SchemaNode::Array { .. } => "an array",
        SchemaNode::Object { .. } => "an object",
        SchemaNode::OneOf { .. } | SchemaNode::AnyOf { .. } | SchemaNode::AllOf { .. } => "a union",
        SchemaNode::Ref { .. } | SchemaNode::Unknown { .. } => "of an unknown type",
    }
}
