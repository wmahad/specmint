use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use specmint::adapter::{OperationNode, ParameterLocation, ParameterNode, SchemaNode};
use specmint::error::{Error, Result};
use specmint::naming::{Slot, property_key, quote};
use specmint_plugin_ts::{
    BodyShape, EnumShape, OperationTypeNames, enum_values_of, response_body_shape,
};

use crate::HookReturnType;
use crate::page_type::{Ty, Types};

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

pub(crate) struct PagingInput<'s> {
    pub plugin: &'s str,
    pub infinite: &'s Infinite,
    pub types: Types<'s>,
    pub names: &'s OperationTypeNames<'s>,
    pub return_type: HookReturnType,
}

impl PagingInput<'_> {
    pub fn resolve(&self) -> Option<std::result::Result<Paging, String>> {
        let parameter = self.infinite.page_parameter(self.names.operation())?;
        Some(self.paging(parameter))
    }

    fn parameter_type(&self, parameter: &ParameterNode) -> Ty {
        if let Some(values) = enum_values_of(&parameter.schema)
            && !self.types.styles.inlines_enums()
            && let Some(name) = self
                .names
                .parameter_enum(ParameterLocation::Query, &parameter.name)
            && self.types.styles.inline_enum_shape(values) == EnumShape::TsEnum
        {
            return self
                .types
                .ts_enum(&name.name, &name.name, &name.slot, values);
        }
        self.types.of(&parameter.schema)
    }

    fn paging(&self, parameter: &ParameterNode) -> std::result::Result<Paging, String> {
        let infinite = self.infinite;
        let key = |name: &str| format!("plugins.{}.infinite.{name}", self.plugin);
        let name = &parameter.name;
        let target = self.parameter_type(parameter);
        let initial = &infinite.initial_page_param;
        let mut initial_page_param = infinite.initial_literal();
        let mut value_import = None;
        if !target.accepts(initial) {
            let Some(member) = target.member(initial) else {
                return Err(format!(
                    "its `{name}` query parameter is {}, which {} `{initial_page_param}` is not",
                    target.describe(),
                    key("initialPageParam"),
                ));
            };
            initial_page_param = member.expression.clone();
            value_import = Some((member.type_name.clone(), member.slot.clone()));
        }
        if infinite.counts_pages() {
            if !target.is_number() {
                return Err(format!(
                    "the default infinite page params count pages, but its `{name}` query parameter is {}; set {} or {}",
                    target.describe(),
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
        let bodies = success_bodies(self.names.operation());
        for (option, path) in [
            ("nextParam", infinite.read_next_param()),
            ("previousParam", infinite.read_previous_param()),
        ] {
            let Some(path) = path else {
                continue;
            };
            if let Err(problem) = self.check_path(&bodies, path, &target) {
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
            nullable,
        })
    }

    fn check_path(
        &self,
        bodies: &[Body],
        path: &[String],
        target: &Ty,
    ) -> std::result::Result<(), String> {
        if bodies.is_empty() {
            return Err(
                "reads the response, but the operation declares no success response".to_string(),
            );
        }
        if has_no_content(bodies) {
            return Err(
                "reads the response, but the operation's success response has no content"
                    .to_string(),
            );
        }
        let missing = || "is not in its response".to_string();
        for body in bodies {
            let shapes = match body {
                Body::NoContent => continue,
                Body::NoSchema => {
                    return Err(
                        "reads the response, but a success response has no schema".to_string()
                    );
                }
                Body::Shapes(shapes) => shapes,
            };
            for shape in shapes {
                let Shape::Schema(schema) = shape else {
                    return Err(missing());
                };
                let leaf = self.types.leaf(schema, path).ok_or_else(missing)?;
                if !leaf.fits_in(target) {
                    return Err(format!(
                        "is {} in its response, but the page query parameter is {}",
                        leaf.describe(),
                        target.describe()
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn counts_past_the_end(&self) -> bool {
        success_bodies(self.names.operation())
            .iter()
            .any(|body| match body {
                Body::NoContent | Body::NoSchema => false,
                Body::Shapes(shapes) => shapes.iter().any(|shape| match shape {
                    Shape::Schema(schema) => !self.types.of(schema).is_list(),
                    Shape::Unknown => false,
                    Shape::Text | Shape::Blob => true,
                }),
            })
    }

    pub fn reads_no_content(&self) -> bool {
        has_no_content(&success_bodies(self.names.operation()))
    }
}

enum Shape {
    Schema(Box<SchemaNode>),
    Text,
    Blob,
    Unknown,
}

enum Body {
    NoContent,
    NoSchema,
    Shapes(Vec<Shape>),
}

fn has_no_content(bodies: &[Body]) -> bool {
    bodies.iter().all(|body| matches!(body, Body::NoContent))
}

fn success_bodies(operation: &OperationNode) -> Vec<Body> {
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
        .map(|code| body(operation, code))
        .collect()
}

fn body(operation: &OperationNode, code: &str) -> Body {
    let Some(contents) = operation
        .response_content
        .get(code)
        .filter(|contents| !contents.is_empty())
    else {
        return Body::NoContent;
    };
    let typed: Vec<_> = contents
        .iter()
        .filter_map(|content| Some((content, content.schema.as_ref()?)))
        .collect();
    let written = |shape: BodyShape<'_>| match shape {
        BodyShape::Schema(schema) | BodyShape::Form(schema) => {
            Shape::Schema(Box::new(schema.without_write_only()))
        }
        BodyShape::Text => Shape::Text,
        BodyShape::Blob => Shape::Blob,
        BodyShape::Unknown => Shape::Unknown,
    };
    match typed.as_slice() {
        [] => Body::NoSchema,
        [_] => {
            let Some(declared) = operation.responses.get(code) else {
                return Body::NoSchema;
            };
            let shape = operation.status_content(code).map(|content| {
                response_body_shape(
                    &content.media_type(),
                    content.schema.as_ref().unwrap_or(declared),
                )
            });
            Body::Shapes(vec![match shape {
                Some(BodyShape::Text) => Shape::Text,
                Some(BodyShape::Blob) => Shape::Blob,
                _ => written(BodyShape::Schema(declared)),
            }])
        }
        many => Body::Shapes(
            many.iter()
                .map(|(content, schema)| {
                    written(response_body_shape(&content.media_type(), schema))
                })
                .collect(),
        ),
    }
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
