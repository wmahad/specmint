use serde_json::Value;
use specmint::adapter::{
    EnumValue, MediaContent, OperationNode, PrimitiveKind, SchemaMap, SchemaNode,
};
use specmint::cycles::resolve_ref_name;
use specmint::naming::quote;

use crate::examples::mismatch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sender {
    Json,
    Text,
    Xml,
    Html,
    Raw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    AsIs,
    ToText,
    JsonText,
}

#[derive(Debug, Clone)]
pub struct ResponsePlan {
    sender: Sender,
    encoding: Encoding,
    headers: Vec<(String, String)>,
    pub example: Option<String>,
}

pub struct Planned {
    pub plan: ResponsePlan,
    pub warnings: Vec<String>,
}

pub fn plan(
    operation: &OperationNode,
    code: &str,
    schema: &SchemaNode,
    schemas: &SchemaMap,
    fallback: &str,
) -> Planned {
    let mut warnings = Vec::new();
    let place = format!("the {code} response of {}", operation.operation_id);
    let content = response_content(operation, code);
    let sender = content.map_or(Sender::Json, |content| sender_for(&content.content_type));
    let encoding = match sender {
        Sender::Json => Encoding::AsIs,
        _ => encoding_for(schema, schemas),
    };
    if encoding == Encoding::JsonText
        && let Some(content) = content
    {
        warnings.push(format!(
            "{place} is {} but its schema is not a string, so its handler sends the body as JSON text",
            content.content_type
        ));
    }
    let mut headers: Vec<(String, String)> = content
        .filter(|content| Some(content.content_type.as_str()) != sender.default_content_type())
        .map(|content| ("Content-Type".to_string(), content.content_type.clone()))
        .into_iter()
        .collect();
    for header in operation.response_headers.get(code).into_iter().flatten() {
        let value = match &header.example {
            Some(example) => header_value(example),
            None => first_enum_value(&header.schema, schemas).map(Ok),
        };
        match value {
            Some(Ok(value)) => headers.push((header.name.clone(), value)),
            Some(Err(reason)) => warnings.push(format!(
                "the {} header of {place} has an example that {reason}, so handlers don't set it",
                header.name
            )),
            None => warnings.push(format!(
                "the {} header of {place} has no example, so handlers don't set it",
                header.name
            )),
        }
    }
    let example = content.and_then(|content| {
        example_literal(
            content,
            schema,
            schemas,
            sender,
            encoding,
            &place,
            fallback,
            &mut warnings,
        )
    });
    Planned {
        plan: ResponsePlan {
            sender,
            encoding,
            headers,
            example,
        },
        warnings,
    }
}

#[allow(clippy::too_many_arguments)]
fn example_literal(
    content: &MediaContent,
    schema: &SchemaNode,
    schemas: &SchemaMap,
    sender: Sender,
    encoding: Encoding,
    place: &str,
    fallback: &str,
    warnings: &mut Vec<String>,
) -> Option<String> {
    let describe = |name: &Option<String>| match name {
        Some(name) => format!("the example `{name}` of {place} ({})", content.content_type),
        None => format!("the example of {place} ({})", content.content_type),
    };
    let Some(example) = content
        .examples
        .iter()
        .find(|example| example.value.is_some())
    else {
        if let Some(external) = content.examples.iter().find_map(|example| {
            example
                .external_value
                .as_ref()
                .map(|url| (&example.name, url))
        }) {
            warnings.push(format!(
                "{} is only an externalValue ({}), which handlers can't inline, so its handler {fallback}",
                describe(external.0),
                external.1
            ));
        }
        return None;
    };
    let value = example.value.as_ref()?;
    let checked = schema.without_write_only();
    if let Some(reason) = mismatch(value, &checked, schemas) {
        warnings.push(format!(
            "{} doesn't match its schema ({reason}), so its handler {fallback}",
            describe(&example.name)
        ));
        return None;
    }
    let text_body = sender != Sender::Json && encoding == Encoding::AsIs;
    Some(match value {
        Value::String(_) => value.to_string(),
        _ if text_body => quote(&value.to_string()),
        _ => value.to_string(),
    })
}

impl ResponsePlan {
    pub fn init(&self, status: &str) -> String {
        let status = if status == "status" {
            "status".to_string()
        } else {
            format!("status: {status}")
        };
        if self.headers.is_empty() {
            return format!("{{ {status} }}");
        }
        let headers: Vec<String> = self
            .headers
            .iter()
            .map(|(name, value)| format!("{}: {}", quote(name), quote(value)))
            .collect();
        format!("{{ {status}, headers: {{ {} }} }}", headers.join(", "))
    }

    pub fn empty(&self, status: &str) -> String {
        format!("new HttpResponse(null, {})", self.init(status))
    }

    pub fn send(&self, body: &str, status: &str) -> String {
        let body = match self.encoding {
            Encoding::AsIs => body.to_string(),
            Encoding::ToText => format!("{body}?.toString()"),
            Encoding::JsonText => format!("JSON.stringify({body})"),
        };
        let init = self.init(status);
        match self.sender {
            Sender::Json => format!("HttpResponse.json({body}, {init})"),
            Sender::Text => format!("HttpResponse.text({body}, {init})"),
            Sender::Xml => format!("HttpResponse.xml({body}, {init})"),
            Sender::Html => format!("HttpResponse.html({body}, {init})"),
            Sender::Raw => format!("new HttpResponse({body}, {init})"),
        }
    }

    pub fn sends_json(&self) -> bool {
        self.sender == Sender::Json
    }
}

fn response_content<'o>(operation: &'o OperationNode, code: &str) -> Option<&'o MediaContent> {
    let contents = operation.response_content.get(code)?;
    contents
        .iter()
        .find(|content| content.content_type == "application/json")
        .or_else(|| contents.iter().find(|content| content.schema.is_some()))
        .or_else(|| contents.first())
}

impl Sender {
    fn default_content_type(self) -> Option<&'static str> {
        match self {
            Sender::Json => Some("application/json"),
            Sender::Text => Some("text/plain"),
            Sender::Xml => Some("text/xml"),
            Sender::Html => Some("text/html"),
            Sender::Raw => None,
        }
    }
}

fn sender_for(content_type: &str) -> Sender {
    let media_type = specmint::adapter::MediaType::parse(content_type);
    let essence = media_type.essence();
    if media_type.is_json() {
        Sender::Json
    } else if essence == "text/html" {
        Sender::Html
    } else if essence.ends_with("/xml") || essence.ends_with("+xml") {
        Sender::Xml
    } else if essence.starts_with("text/") {
        Sender::Text
    } else {
        Sender::Raw
    }
}

fn encoding_for(schema: &SchemaNode, schemas: &SchemaMap) -> Encoding {
    let resolved = match schema {
        SchemaNode::Ref { name } => schemas.get(resolve_ref_name(name, schemas)),
        other => Some(other),
    };
    match resolved {
        None | Some(SchemaNode::Unknown { .. }) => Encoding::AsIs,
        Some(SchemaNode::Primitive {
            primitive: PrimitiveKind::String,
            ..
        }) => Encoding::AsIs,
        Some(SchemaNode::Primitive { .. }) => Encoding::ToText,
        Some(SchemaNode::Enum { values, .. })
            if values
                .iter()
                .all(|value| matches!(value, EnumValue::String(_))) =>
        {
            Encoding::AsIs
        }
        Some(SchemaNode::Enum { .. }) => Encoding::ToText,
        Some(_) => Encoding::JsonText,
    }
}

fn header_value(value: &Value) -> Option<Result<String, &'static str>> {
    Some(match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(number) => Ok(number.to_string()),
        Value::Bool(flag) => Ok(flag.to_string()),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::String(text) => Ok(text.clone()),
                Value::Number(_) | Value::Bool(_) => Ok(item.to_string()),
                _ => Err("is not a list of plain values"),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(|items| items.join(",")),
        Value::Null => return None,
        Value::Object(_) => Err("is an object"),
    })
}

fn first_enum_value(schema: &SchemaNode, schemas: &SchemaMap) -> Option<String> {
    let resolved = match schema {
        SchemaNode::Ref { name } => schemas.get(resolve_ref_name(name, schemas))?,
        other => other,
    };
    let SchemaNode::Enum { values, .. } = resolved else {
        return None;
    };
    values.iter().find_map(|value| match value {
        EnumValue::String(text) => Some(text.clone()),
        EnumValue::Number(number) => Some(number.to_string()),
        EnumValue::Bool(flag) => Some(flag.to_string()),
        EnumValue::Null => None,
    })
}
