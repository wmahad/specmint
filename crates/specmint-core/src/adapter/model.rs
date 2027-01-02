use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub type SchemaMap = IndexMap<String, SchemaNode>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedSpec {
    pub meta: SpecMeta,
    pub schemas: SchemaMap,
    pub operations: Vec<OperationNode>,
    #[serde(default)]
    pub security_schemes: SecuritySchemes,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub servers: Vec<ServerNode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

impl ParsedSpec {
    pub fn any_schema(&self, test: &dyn Fn(&SchemaNode) -> bool) -> bool {
        let operation_schemas = self.operations.iter().flat_map(|op| {
            op.parameters
                .iter()
                .map(|param| &param.schema)
                .chain(op.request_body.iter())
                .chain(op.responses.values())
                .chain(
                    op.request_content
                        .iter()
                        .chain(op.response_content.values().flatten())
                        .filter_map(|content| content.schema.as_ref()),
                )
                .chain(op.response_headers.values().flatten().map(|h| &h.schema))
        });
        self.schemas
            .values()
            .chain(operation_schemas)
            .any(|schema| schema.any_node(test))
    }
}

impl SchemaNode {
    pub fn children(&self) -> Vec<&SchemaNode> {
        match self {
            SchemaNode::Object {
                properties,
                additional_properties,
                ..
            } => properties
                .values()
                .chain(additional_properties.as_deref())
                .collect(),
            SchemaNode::Array { items, .. } => vec![items],
            SchemaNode::AllOf { items, .. }
            | SchemaNode::OneOf { items, .. }
            | SchemaNode::AnyOf { items, .. } => items.iter().collect(),
            SchemaNode::Ref { .. }
            | SchemaNode::Primitive { .. }
            | SchemaNode::Enum { .. }
            | SchemaNode::Unknown { .. } => Vec::new(),
        }
    }

    pub fn any_node(&self, test: &dyn Fn(&SchemaNode) -> bool) -> bool {
        test(self)
            || self
                .children()
                .into_iter()
                .any(|child| child.any_node(test))
    }

    pub fn reaches(&self, schemas: &SchemaMap, test: &dyn Fn(&SchemaNode) -> bool) -> bool {
        let mut seen = HashSet::new();
        let mut pending = vec![self];
        while let Some(schema) = pending.pop() {
            if test(schema) {
                return true;
            }
            match schema {
                SchemaNode::Ref { name } => {
                    if seen.insert(name.as_str()) {
                        pending.extend(schemas.get(name));
                    }
                }
                other => pending.extend(other.children()),
            }
        }
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerNode {
    pub url: String,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub variables: IndexMap<String, ServerVariable>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerVariable {
    pub default: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed: Vec<String>,
}

pub type SecurityRequirement = IndexMap<String, Vec<String>>;

pub type SecuritySchemes = IndexMap<String, SecurityScheme>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SecurityScheme {
    ApiKey {
        name: String,
        location: ApiKeyLocation,
    },
    Http {
        scheme: String,
    },
    #[serde(rename = "oauth2")]
    OAuth2 {
        flows: IndexMap<String, OAuthFlow>,
    },
    OpenIdConnect {
        url: String,
    },
    #[serde(rename = "mutualTLS")]
    MutualTls,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApiKeyLocation {
    Header,
    Query,
    Cookie,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthFlow {
    pub authorization_url: Option<String>,
    pub token_url: Option<String>,
    pub refresh_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecMeta {
    pub title: Option<String>,
    pub version: Option<String>,
    pub openapi: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperationNode {
    pub operation_id: String,
    pub method: String,
    pub path: String,
    pub tags: Vec<String>,
    pub parameters: Vec<ParameterNode>,
    pub request_body: Option<SchemaNode>,
    #[serde(default)]
    pub request_body_required: bool,
    #[serde(default)]
    pub request_content: Vec<MediaContent>,
    pub responses: IndexMap<String, SchemaNode>,
    #[serde(default)]
    pub response_content: IndexMap<String, Vec<MediaContent>>,
    #[serde(default)]
    pub response_headers: IndexMap<String, Vec<ParameterNode>>,
    #[serde(default)]
    pub security: Vec<SecurityRequirement>,
    #[serde(default)]
    pub servers: Vec<String>,
}

impl OperationNode {
    pub fn default_request_content(&self) -> Option<&MediaContent> {
        default_content(&self.request_content)
    }

    pub fn code_path(&self) -> String {
        self.parameters
            .iter()
            .filter(|param| param.location == ParameterLocation::Path)
            .filter_map(|param| Some((param.spec_name.as_deref()?, param.name.as_str())))
            .fold(self.path.clone(), |path, (spec_name, name)| {
                path.replace(&format!("{{{spec_name}}}"), &format!("{{{name}}}"))
            })
    }

    pub fn default_response_content(&self, code: &str) -> Option<&MediaContent> {
        let contents = self.response_content.get(code)?;
        self.status_content(code)
            .or_else(|| {
                contents
                    .iter()
                    .find(|content| content.content_type == "application/json")
            })
            .or_else(|| contents.first())
    }

    pub fn status_content(&self, code: &str) -> Option<&MediaContent> {
        let typed = |content: &&MediaContent| content.schema.is_some();
        let contents = self.response_content.get(code)?;
        contents
            .iter()
            .find(|content| content.content_type == "application/json" && typed(content))
            .or_else(|| contents.iter().find(typed))
    }
}

pub(crate) fn default_content(contents: &[MediaContent]) -> Option<&MediaContent> {
    let json = |content: &&MediaContent| content.media_type().is_json();
    let typed = |content: &&MediaContent| content.schema.is_some();
    contents
        .iter()
        .find(|content| json(content) && typed(content))
        .or_else(|| contents.iter().find(typed))
        .or_else(|| contents.iter().find(json))
        .or_else(|| contents.first())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaContent {
    pub content_type: String,
    pub schema: Option<SchemaNode>,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub encoding: IndexMap<String, BodyEncoding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<MediaExample>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_example: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub identical_components: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaExample {
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_value: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyEncoding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<ParameterStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explode: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_reserved: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<String>,
}

impl MediaContent {
    pub fn media_type(&self) -> MediaType {
        MediaType::parse(&self.content_type)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaType {
    essence: String,
}

impl MediaType {
    pub fn parse(content_type: &str) -> Self {
        let essence = content_type.split(';').next().unwrap_or_default();
        Self {
            essence: essence.trim().to_ascii_lowercase(),
        }
    }

    pub fn covers(&self, other: &MediaType) -> bool {
        match self.essence().split_once('/') {
            Some(("*", "*")) => true,
            Some((kind, "*")) => other
                .essence()
                .split_once('/')
                .is_some_and(|(wanted, _)| wanted == kind),
            _ => self == other,
        }
    }

    pub fn essence(&self) -> &str {
        &self.essence
    }

    pub fn subtype(&self) -> &str {
        self.essence
            .rsplit_once('/')
            .map_or(self.essence.as_str(), |(_, subtype)| subtype)
    }

    pub fn is_binary(&self) -> bool {
        let essence = self.essence.as_str();
        !self.is_json()
            && (essence == "application/octet-stream"
                || essence == "application/pdf"
                || ["image/", "audio/", "video/"]
                    .iter()
                    .any(|prefix| essence.starts_with(prefix)))
    }

    pub fn is_form_urlencoded(&self) -> bool {
        self.essence == "application/x-www-form-urlencoded"
    }

    pub fn is_multipart_form(&self) -> bool {
        self.essence == "multipart/form-data"
    }

    pub fn is_json(&self) -> bool {
        matches!(self.essence.as_str(), "application/json" | "text/json")
            || self.essence.ends_with("+json")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParameterNode {
    pub name: String,
    pub location: ParameterLocation,
    pub required: bool,
    pub schema: SchemaNode,
    #[serde(default)]
    pub style: Option<ParameterStyle>,
    #[serde(default)]
    pub explode: Option<bool>,
    #[serde(default)]
    pub allow_reserved: bool,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_examples: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ParameterStyle {
    Form,
    Label,
    Matrix,
    SpaceDelimited,
    PipeDelimited,
    DeepObject,
}

impl ParameterStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Form => "form",
            Self::Label => "label",
            Self::Matrix => "matrix",
            Self::SpaceDelimited => "spaceDelimited",
            Self::PipeDelimited => "pipeDelimited",
            Self::DeepObject => "deepObject",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ParameterLocation {
    Query,
    Path,
    Header,
    Cookie,
}

impl ParameterLocation {
    pub const ALL: [Self; 4] = [Self::Path, Self::Query, Self::Header, Self::Cookie];

    pub fn name(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Query => "query",
            Self::Header => "header",
            Self::Cookie => "cookie",
        }
    }

    pub fn options_key(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Query => "query",
            Self::Header => "headers",
            Self::Cookie => "cookies",
        }
    }

    pub fn type_word(self) -> &'static str {
        match self {
            Self::Path => "Path",
            Self::Query => "Query",
            Self::Header => "Header",
            Self::Cookie => "Cookie",
        }
    }

    pub fn group_word(self) -> &'static str {
        match self {
            Self::Path => "Path",
            Self::Query => "Query",
            Self::Header => "Headers",
            Self::Cookie => "Cookies",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SchemaNode {
    Ref {
        name: String,
    },
    Object {
        properties: IndexMap<String, SchemaNode>,
        required: Vec<String>,
        #[serde(default)]
        readonly_properties: Vec<String>,
        #[serde(default)]
        writeonly_properties: Vec<String>,
        additional_properties: Option<Box<SchemaNode>>,
        nullable: bool,
        description: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        untyped: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        typeless: bool,
    },
    Array {
        items: Box<SchemaNode>,
        #[serde(default)]
        length: LengthBounds,
        nullable: bool,
        description: Option<String>,
    },
    Enum {
        values: Vec<EnumValue>,
        nullable: bool,
        description: Option<String>,
        #[serde(default)]
        is_const: bool,
    },
    Primitive {
        primitive: PrimitiveKind,
        format: Option<String>,
        #[serde(default)]
        constraints: Constraints,
        nullable: bool,
        description: Option<String>,
    },
    AllOf {
        items: Vec<SchemaNode>,
        nullable: bool,
    },
    OneOf {
        items: Vec<SchemaNode>,
        nullable: bool,
        discriminator: Option<Discriminator>,
    },
    AnyOf {
        items: Vec<SchemaNode>,
        nullable: bool,
        #[serde(default)]
        discriminator: Option<Discriminator>,
    },
    Unknown {
        description: Option<String>,
    },
}

impl SchemaNode {
    pub fn without_write_only(&self) -> SchemaNode {
        match self {
            SchemaNode::Object {
                properties,
                required,
                readonly_properties,
                writeonly_properties,
                additional_properties,
                nullable,
                description,
                untyped,
                typeless,
            } => {
                let properties: indexmap::IndexMap<_, _> = properties
                    .iter()
                    .filter(|(name, _)| !writeonly_properties.iter().any(|w| w == *name))
                    .map(|(k, v)| (k.clone(), v.without_write_only()))
                    .collect();
                let required: Vec<_> = required
                    .iter()
                    .filter(|name| !writeonly_properties.iter().any(|w| w == *name))
                    .cloned()
                    .collect();
                SchemaNode::Object {
                    properties,
                    required,
                    readonly_properties: readonly_properties.clone(),
                    writeonly_properties: vec![],
                    additional_properties: additional_properties
                        .as_ref()
                        .map(|a| Box::new(a.without_write_only())),
                    nullable: *nullable,
                    description: description.clone(),
                    untyped: *untyped,
                    typeless: *typeless,
                }
            }
            SchemaNode::Array {
                items,
                length,
                nullable,
                description,
            } => SchemaNode::Array {
                items: Box::new(items.without_write_only()),
                length: *length,
                nullable: *nullable,
                description: description.clone(),
            },
            SchemaNode::AllOf { items, nullable } => SchemaNode::AllOf {
                items: items.iter().map(SchemaNode::without_write_only).collect(),
                nullable: *nullable,
            },
            SchemaNode::OneOf {
                items,
                nullable,
                discriminator,
            } => SchemaNode::OneOf {
                items: items.iter().map(SchemaNode::without_write_only).collect(),
                nullable: *nullable,
                discriminator: discriminator.clone(),
            },
            SchemaNode::AnyOf {
                items,
                nullable,
                discriminator,
            } => SchemaNode::AnyOf {
                items: items.iter().map(SchemaNode::without_write_only).collect(),
                nullable: *nullable,
                discriminator: discriminator.clone(),
            },
            other => other.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct LengthBounds {
    pub min: Option<u32>,
    pub max: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct NumberBounds {
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub exclusive_minimum: Option<f64>,
    pub exclusive_maximum: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiple_of: Option<f64>,
}

const MOST_DECIMALS: u32 = 9;
const SAFE_INTEGER: u128 = 1 << 53;

pub fn common_multiple(own: f64, other: f64) -> Option<f64> {
    let (digits, decimals) = written_digits(own)?;
    let (other_digits, other_decimals) = written_digits(other)?;
    let shared = decimals.max(other_decimals);
    let whole =
        |digits: u128, decimals: u32| digits.checked_mul(10u128.checked_pow(shared - decimals)?);
    let (first, second) = (
        whole(digits, decimals)?,
        whole(other_digits, other_decimals)?,
    );
    if first == 0 || second == 0 {
        return None;
    }
    if first % second == 0 {
        return Some(own);
    }
    if second % first == 0 {
        return Some(other);
    }
    let (mut divisor, mut rest) = (first, second);
    while rest != 0 {
        (divisor, rest) = (rest, divisor % rest);
    }
    let multiple = (first / divisor).checked_mul(second)?;
    (shared <= MOST_DECIMALS && multiple < SAFE_INTEGER)
        .then(|| multiple as f64 / 10f64.powi(shared as i32))
}

fn written_digits(step: f64) -> Option<(u128, u32)> {
    let text = step.to_string();
    let (whole, decimals) = text.split_once('.').unwrap_or((&text, ""));
    let digits = format!("{whole}{decimals}").parse().ok()?;
    Some((digits, decimals.len() as u32))
}

impl NumberBounds {
    pub fn with_multiple_of(self, multiple_of: Option<f64>) -> Self {
        Self {
            multiple_of: multiple_of.filter(|step| step.is_finite() && *step > 0.0),
            ..self
        }
    }

    pub fn from_flags(
        minimum: Option<f64>,
        maximum: Option<f64>,
        exclusive_minimum: bool,
        exclusive_maximum: bool,
    ) -> Self {
        let split = |bound: Option<f64>, exclusive: bool| {
            if exclusive {
                (None, bound)
            } else {
                (bound, None)
            }
        };
        let (minimum, exclusive_minimum) = split(minimum, exclusive_minimum);
        let (maximum, exclusive_maximum) = split(maximum, exclusive_maximum);
        Self {
            minimum,
            maximum,
            exclusive_minimum,
            exclusive_maximum,
            multiple_of: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Constraints {
    #[serde(default)]
    pub length: LengthBounds,
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default)]
    pub number: NumberBounds,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Discriminator {
    pub property_name: String,
    pub mapping: IndexMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum EnumValue {
    String(String),
    Number(f64),
    Bool(bool),
    Null,
}

impl EnumValue {
    pub fn matches(&self, value: &serde_json::Value) -> bool {
        match (self, value) {
            (Self::String(expected), serde_json::Value::String(value)) => expected == value,
            (Self::Number(expected), serde_json::Value::Number(value)) => {
                value.as_f64() == Some(*expected)
            }
            (Self::Bool(expected), serde_json::Value::Bool(value)) => expected == value,
            (Self::Null, serde_json::Value::Null) => true,
            _ => false,
        }
    }

    pub fn literal(&self) -> String {
        match self {
            EnumValue::String(value) => crate::naming::quote(value),
            EnumValue::Number(value) => value.to_string(),
            EnumValue::Bool(value) => value.to_string(),
            EnumValue::Null => "null".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PrimitiveKind {
    String,
    Number,
    Integer,
    Boolean,
    Null,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(props: &[(&str, SchemaNode)], required: &[&str], write_only: &[&str]) -> SchemaNode {
        SchemaNode::Object {
            properties: props
                .iter()
                .map(|(name, schema)| (name.to_string(), schema.clone()))
                .collect(),
            required: required.iter().map(|r| r.to_string()).collect(),
            readonly_properties: vec![],
            writeonly_properties: write_only.iter().map(|w| w.to_string()).collect(),
            additional_properties: None,
            nullable: false,
            description: None,
            untyped: false,
            typeless: false,
        }
    }

    fn string() -> SchemaNode {
        SchemaNode::Primitive {
            primitive: PrimitiveKind::String,
            format: None,
            nullable: false,
            constraints: Constraints::default(),
            description: None,
        }
    }

    #[test]
    fn without_write_only_drops_nested_write_only_fields_and_keeps_refs() {
        let secret = SchemaNode::Ref {
            name: "Secret".into(),
        };
        let schema = SchemaNode::Array {
            items: Box::new(object(
                &[
                    ("id", string()),
                    ("password", string()),
                    ("secret", secret.clone()),
                ],
                &["id", "password"],
                &["password"],
            )),
            length: LengthBounds::default(),
            nullable: false,
            description: None,
        };

        let expected = SchemaNode::Array {
            items: Box::new(object(
                &[("id", string()), ("secret", secret)],
                &["id"],
                &[],
            )),
            length: LengthBounds::default(),
            nullable: false,
            description: None,
        };
        assert_eq!(
            serde_json::to_value(schema.without_write_only()).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }
}
