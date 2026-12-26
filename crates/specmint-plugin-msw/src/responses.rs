use serde_json::Value;
use specmint::adapter::{
    EnumValue, MediaContent, OperationNode, ParameterNode, PrimitiveKind, SchemaMap, SchemaNode,
};
use specmint::config::Mapped;
use specmint::cycles::resolve_ref_name;
use specmint::naming::quote;

use crate::examples::{Literal, Typing, literal, mismatch};
use specmint_plugin_ts::text_scalar_schema;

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
    IsoText,
    JsonText,
}

#[derive(Debug, Clone)]
pub struct ResponsePlan {
    sender: Sender,
    encoding: Encoding,
    headers: Vec<(String, String)>,
    pub example: Option<ExampleBody>,
    text_variant: Option<TextVariant>,
    blob: bool,
    blob_type: Option<String>,
    bigint: bool,
    untyped: bool,
}

#[derive(Debug, Clone)]
struct TextVariant {
    sender: Sender,
    content_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExampleBody {
    Typed { literal: String, asserted: bool },
    Literal(String),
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
    typing: &Typing,
) -> Planned {
    let mut warnings = Vec::new();
    let place = format!("the {code} response of {}", operation.operation_id);
    let content = operation.default_response_content(code);
    let sender = content.map_or(Sender::Json, |content| sender_for(&content.content_type));
    let encoding = match sender {
        Sender::Json => Encoding::AsIs,
        _ if typing
            .mapping
            .of(resolve(schema, schemas).unwrap_or(schema))
            == Some(Mapped::Date) =>
        {
            Encoding::IsoText
        }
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
        if let Some(value) = header_value(header, schemas, &place, &mut warnings) {
            headers.push((header.name.clone(), value));
        }
    }
    let is_range = code != "default" && code.parse::<u16>().is_err();
    let example = if is_range {
        if has_example(operation, code) {
            warnings.push(format!(
                "{place} has an example, which is not used, because handlers have no case for a status range"
            ));
        }
        None
    } else if code == "204" {
        if has_example(operation, code) {
            warnings.push(format!(
                "{place} has an example, which is not used, because a 204 has no body"
            ));
        }
        None
    } else {
        content.and_then(|content| {
            warn_other_media_examples(operation, code, content, &place, &mut warnings);
            ExampleChoice {
                content,
                schema,
                scalar: text_scalar_schema(operation, code, schemas),
                schemas,
                typing,
                sender,
                encoding,
                place: &place,
                fallback,
            }
            .body(&mut warnings)
        })
    };
    Planned {
        plan: ResponsePlan {
            sender,
            encoding,
            headers,
            example,
            text_variant: content
                .filter(|_| sender == Sender::Json && !may_be_string(schema, schemas, 0))
                .and_then(|_| text_variant(operation, code)),
            blob: false,
            blob_type: binary_type(operation, code),
            bigint: typing.bigint,
            untyped: types_as_unknown(schema, schemas),
        },
        warnings,
    }
}

fn has_example(operation: &OperationNode, code: &str) -> bool {
    operation
        .response_content
        .get(code)
        .into_iter()
        .flatten()
        .any(|content| !content.examples.is_empty() || content.schema_example.is_some())
}

fn warn_other_media_examples(
    operation: &OperationNode,
    code: &str,
    chosen: &MediaContent,
    place: &str,
    warnings: &mut Vec<String>,
) {
    for other in operation.response_content.get(code).into_iter().flatten() {
        if other.content_type != chosen.content_type && !other.examples.is_empty() {
            warnings.push(format!(
                "{place} has an example for {}, which is not used, because handlers send {}",
                other.content_type, chosen.content_type
            ));
        }
    }
}

struct ExampleChoice<'a> {
    content: &'a MediaContent,
    schema: &'a SchemaNode,
    scalar: Option<&'a SchemaNode>,
    schemas: &'a SchemaMap,
    typing: &'a Typing,
    sender: Sender,
    encoding: Encoding,
    place: &'a str,
    fallback: &'a str,
}

struct Candidate<'a> {
    description: String,
    value: &'a Value,
}

impl ExampleChoice<'_> {
    fn body(&self, warnings: &mut Vec<String>) -> Option<ExampleBody> {
        let candidates = self.candidates();
        let checked = self.schema.without_write_only();
        let mut rejected = Vec::new();
        let mut chosen = None;
        for candidate in &candidates {
            match self.accept(candidate.value, &checked) {
                Ok(body) => {
                    chosen.get_or_insert((candidate, body));
                }
                Err(reason) => rejected.push((candidate, reason)),
            }
        }
        let outcome = match &chosen {
            Some((candidate, _)) => format!("uses {}", candidate.description),
            None => self.fallback.to_string(),
        };
        for (candidate, reason) in &rejected {
            warnings.push(format!(
                "{} doesn't match its schema ({reason}), so its handler {outcome}",
                candidate.description
            ));
        }
        for example in &self.content.examples {
            if example.value.is_none()
                && let Some(url) = &example.external_value
            {
                warnings.push(format!(
                    "{} is only an externalValue ({url}), which handlers can't inline, so its handler {outcome}",
                    self.describe(&example.name)
                ));
            }
        }
        if let (Some((candidate, _)), Some(schema_example)) =
            (&chosen, &self.content.schema_example)
            && candidate.value != schema_example
            && !rejected
                .iter()
                .any(|(other, _)| other.value == schema_example)
        {
            warnings.push(format!(
                "the schema example of {} ({}) is not used, because its handler sends {}",
                self.place, self.content.content_type, candidate.description
            ));
        }
        chosen.map(|(_, body)| body)
    }

    fn candidates(&self) -> Vec<Candidate<'_>> {
        let media = self.content.examples.iter().filter_map(|example| {
            Some(Candidate {
                description: self.describe(&example.name),
                value: example.value.as_ref()?,
            })
        });
        let schema = self.content.schema_example.as_ref().map(|value| Candidate {
            description: format!(
                "the schema example of {} ({})",
                self.place, self.content.content_type
            ),
            value,
        });
        media.chain(schema).collect()
    }

    fn describe(&self, name: &Option<String>) -> String {
        let Self { place, content, .. } = self;
        match name {
            Some(name) => format!("the example `{name}` of {place} ({})", content.content_type),
            None => format!("the example of {place} ({})", content.content_type),
        }
    }

    fn accept(&self, value: &Value, checked: &SchemaNode) -> Result<ExampleBody, String> {
        if self.sender != Sender::Json
            && let Value::String(text) = value
            && (self.encoding != Encoding::AsIs || is_binary(checked, self.schemas))
        {
            return Ok(ExampleBody::Literal(quote(text)));
        }
        let scalar = self
            .scalar
            .filter(|_| matches!(value, Value::Number(_) | Value::Bool(_)));
        if let Some(reason) = mismatch(value, scalar.unwrap_or(checked), self.schemas) {
            return Err(reason);
        }
        let text_body = self.sender != Sender::Json && self.encoding == Encoding::AsIs;
        if !matches!(value, Value::String(_)) && (scalar.is_some() || text_body) {
            return Ok(ExampleBody::Typed {
                literal: quote(&value.to_string()),
                asserted: false,
            });
        }
        let Literal { text, asserted } = literal(value, checked, self.schemas, self.typing);
        Ok(ExampleBody::Typed {
            literal: text,
            asserted,
        })
    }
}

fn resolve<'a>(schema: &'a SchemaNode, schemas: &'a SchemaMap) -> Option<&'a SchemaNode> {
    match schema {
        SchemaNode::Ref { name } => schemas.get(resolve_ref_name(name, schemas)),
        other => Some(other),
    }
}

fn is_binary(schema: &SchemaNode, schemas: &SchemaMap) -> bool {
    matches!(
        resolve(schema, schemas),
        Some(SchemaNode::Primitive { format: Some(format), .. }) if format == "binary"
    )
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

    pub fn accept_blob(&mut self) {
        self.blob = self.sender != Sender::Raw;
    }

    pub fn send(&self, body: &str, status: &str) -> String {
        let sent = self.send_by_type(body, status);
        if !self.blob {
            return sent;
        }
        let mut raw = self.clone();
        raw.headers.retain(|(name, _)| name != "Content-Type");
        let mut init = raw.init(status);
        if let Some(blob_type) = &self.blob_type {
            let content_type = format!("'Content-Type': {body}.type || {}", quote(blob_type));
            init = match init.strip_suffix(" } }") {
                Some(headers) if !raw.headers.is_empty() => {
                    format!("{headers}, {content_type} }} }}")
                }
                _ => format!(
                    "{}, headers: {{ {content_type} }} }}",
                    init.trim_end_matches(" }")
                ),
            };
        }
        format!("{body} instanceof Blob ? new HttpResponse({body}, {init}) : {sent}")
    }

    fn send_by_type(&self, body: &str, status: &str) -> String {
        let Some(variant) = &self.text_variant else {
            return self.send_as_planned(body, status);
        };
        format!(
            "typeof {body} === 'string' ? {} : {}",
            self.as_variant(variant).send_as_planned(body, status),
            self.send_as_planned(body, status)
        )
    }

    fn as_variant(&self, variant: &TextVariant) -> Self {
        let mut headers = self.headers.clone();
        headers.retain(|(name, _)| name != "Content-Type");
        if Some(variant.content_type.as_str()) != variant.sender.default_content_type() {
            headers.insert(
                0,
                ("Content-Type".to_string(), variant.content_type.clone()),
            );
        }
        Self {
            sender: variant.sender,
            encoding: Encoding::AsIs,
            headers,
            example: None,
            text_variant: None,
            blob: false,
            blob_type: None,
            bigint: self.bigint,
            untyped: self.untyped,
        }
    }

    fn send_as_planned(&self, body: &str, status: &str) -> String {
        let body = match self.encoding {
            Encoding::AsIs => body.to_string(),
            Encoding::ToText => format!("{body}?.toString()"),
            Encoding::IsoText => format!("{body}?.toISOString()"),
            Encoding::JsonText if self.bigint => format!("bigintText({body})"),
            Encoding::JsonText => format!("JSON.stringify({body})"),
        };
        let body = if self.untyped { self.cast(&body) } else { body };
        let init = self.init(status);
        match self.sender {
            Sender::Json if self.bigint => format!("bigintJson({body}, {init})"),
            Sender::Json => format!("HttpResponse.json({body}, {init})"),
            Sender::Text => format!("HttpResponse.text({body}, {init})"),
            Sender::Xml => format!("HttpResponse.xml({body}, {init})"),
            Sender::Html => format!("HttpResponse.html({body}, {init})"),
            Sender::Raw => format!("new HttpResponse({body}, {init})"),
        }
    }

    fn cast(&self, body: &str) -> String {
        let method = match self.sender {
            Sender::Json if self.bigint => return body.to_string(),
            Sender::Json => "json",
            Sender::Text => "text",
            Sender::Xml => "xml",
            Sender::Html => "html",
            Sender::Raw => return format!("{body} as BodyInit | null | undefined"),
        };
        format!("{body} as Parameters<typeof HttpResponse.{method}>[0]")
    }

    pub fn send_literal(&self, literal: &str, status: &str) -> String {
        Self {
            encoding: Encoding::AsIs,
            text_variant: None,
            blob: false,
            ..self.clone()
        }
        .send(literal, status)
    }

    pub fn sends_json(&self) -> bool {
        self.sender == Sender::Json
    }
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

pub fn types_as_unknown(schema: &SchemaNode, schemas: &SchemaMap) -> bool {
    let mut pending = vec![schema];
    let mut seen = 0;
    while let Some(next) = pending.pop() {
        seen += 1;
        if seen > 256 {
            return false;
        }
        match next {
            SchemaNode::Unknown { .. } => return true,
            SchemaNode::Ref { .. } => pending.extend(resolve(next, schemas)),
            SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
                pending.extend(items);
            }
            _ => {}
        }
    }
    false
}

fn encoding_for(schema: &SchemaNode, schemas: &SchemaMap) -> Encoding {
    match resolve(schema, schemas) {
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

fn text_variant(operation: &OperationNode, code: &str) -> Option<TextVariant> {
    operation
        .response_content
        .get(code)?
        .iter()
        .map(|content| TextVariant {
            sender: sender_for(&content.content_type),
            content_type: content.content_type.clone(),
        })
        .find(|variant| matches!(variant.sender, Sender::Xml | Sender::Text | Sender::Html))
}

fn binary_type(operation: &OperationNode, code: &str) -> Option<String> {
    let content = operation
        .response_content
        .get(code)?
        .iter()
        .find(|content| sender_for(&content.content_type) == Sender::Raw)?;
    Some(if content.content_type.contains('*') {
        "application/octet-stream".to_string()
    } else {
        content.content_type.clone()
    })
}

fn may_be_string(schema: &SchemaNode, schemas: &SchemaMap, depth: usize) -> bool {
    if depth > 64 {
        return true;
    }
    let any = |items: &[SchemaNode]| {
        items
            .iter()
            .any(|item| may_be_string(item, schemas, depth + 1))
    };
    match schema {
        SchemaNode::Ref { name } => schemas
            .get(resolve_ref_name(name, schemas))
            .is_none_or(|target| may_be_string(target, schemas, depth + 1)),
        SchemaNode::Unknown { .. } => true,
        SchemaNode::Primitive { primitive, .. } => *primitive == PrimitiveKind::String,
        SchemaNode::Enum { values, .. } => values
            .iter()
            .any(|value| matches!(value, EnumValue::String(_))),
        SchemaNode::AllOf { items, .. }
        | SchemaNode::OneOf { items, .. }
        | SchemaNode::AnyOf { items, .. } => any(items),
        SchemaNode::Object { .. } | SchemaNode::Array { .. } => false,
    }
}

fn header_value(
    header: &ParameterNode,
    schemas: &SchemaMap,
    place: &str,
    warnings: &mut Vec<String>,
) -> Option<String> {
    let mut reasons = Vec::new();
    let value = header
        .examples
        .iter()
        .filter_map(header_text)
        .find_map(|text| match text.and_then(sendable) {
            Ok(text) => Some(text),
            Err(reason) => {
                reasons.push(reason);
                None
            }
        });
    let has_example = !reasons.is_empty() || value.is_some();
    let value = value.or_else(|| {
        if !reasons.is_empty() {
            return None;
        }
        first_enum_value(&header.schema, schemas).and_then(|text| sendable(text).ok())
    });
    let outcome = if value.is_some() {
        "handlers use a later one"
    } else {
        "handlers don't set it"
    };
    for reason in reasons {
        warnings.push(format!(
            "the {} header of {place} has an example that {reason}, so {outcome}",
            header.name
        ));
    }
    let external_outcome = if value.is_some() {
        "handlers send another value"
    } else {
        "handlers don't set it"
    };
    for url in &header.external_examples {
        warnings.push(format!(
            "the {} header of {place} has an example that is only an externalValue ({url}), which handlers can't inline, so {external_outcome}",
            header.name
        ));
    }
    if value.is_none() && !has_example && header.external_examples.is_empty() {
        warnings.push(format!(
            "the {} header of {place} has no example, so handlers don't set it",
            header.name
        ));
    }
    value
}

fn header_text(value: &Value) -> Option<Result<String, &'static str>> {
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

fn sendable(text: String) -> Result<String, &'static str> {
    if text.contains(['\r', '\n', '\0']) {
        Err("has a line break or NUL, which HTTP headers can't carry")
    } else if text.chars().any(|c| c > '\u{ff}') {
        Err("has characters outside Latin-1, which HTTP headers can't carry")
    } else {
        Ok(text)
    }
}

fn first_enum_value(schema: &SchemaNode, schemas: &SchemaMap) -> Option<String> {
    let SchemaNode::Enum { values, .. } = resolve(schema, schemas)? else {
        return None;
    };
    values.iter().find_map(|value| match value {
        EnumValue::String(text) => Some(text.clone()),
        EnumValue::Number(number) => Some(number.to_string()),
        EnumValue::Bool(flag) => Some(flag.to_string()),
        EnumValue::Null => None,
    })
}
