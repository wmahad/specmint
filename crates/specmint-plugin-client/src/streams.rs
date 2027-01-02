use indexmap::{IndexMap, IndexSet};

use specmint::adapter::{EnumValue, MediaContent, OperationNode, SchemaMap, SchemaNode};
use specmint::naming::{Naming, Slot, object_key, quote};

use crate::{is_text, resolve};

pub(crate) const STREAMS_FILE: &str = "streams.ts";

pub(crate) const STREAMS_TEMPLATE: &str = include_str!("../templates/streams.ts");

pub(crate) const UNCHECKED_BODY: &str = "uncheckedBody";

pub(crate) const IMPORTS: [&str; 7] = [
    "ServerSentEvent",
    "StreamOptions",
    "StreamResult",
    "TypedEvent",
    "streamMediaTypes",
    "toStream",
    UNCHECKED_BODY,
];

const EVENT_STREAM: &str = "text/event-stream";

const STREAMING_MEDIA_TYPES: [&str; 3] =
    [EVENT_STREAM, "application/x-ndjson", "application/jsonl"];

const EVENT_FIELDS: [&str; 4] = ["event", "data", "id", "retry"];

pub fn success_codes<T>(responses: &IndexMap<String, T>) -> Vec<&String> {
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

fn success_contents(operation: &OperationNode) -> Vec<&MediaContent> {
    success_codes(&operation.response_content)
        .into_iter()
        .flat_map(|code| &operation.response_content[code])
        .collect()
}

pub fn streaming_media_type(operation: &OperationNode) -> Option<String> {
    success_contents(operation)
        .into_iter()
        .map(|content| content.media_type().essence().to_string())
        .find(|essence| STREAMING_MEDIA_TYPES.contains(&essence.as_str()))
}

fn has_no_body(operation: &OperationNode) -> bool {
    operation.method.eq_ignore_ascii_case("head")
}

fn streamed_content(operation: &OperationNode) -> Option<&MediaContent> {
    streaming_media_type(operation)?;
    match success_contents(operation).as_slice() {
        [only] => Some(only),
        _ => None,
    }
}

pub(crate) fn stream_warning(operation: &OperationNode, streaming: bool) -> Option<String> {
    let media_type = streaming_media_type(operation).filter(|_| !has_no_body(operation))?;
    let id = &operation.operation_id;
    match (streamed_content(operation), streaming) {
        (Some(_), false) => Some(format!(
            "{id} streams its response as {media_type}, which the client reads whole once the stream ends; set plugins.client.streaming to read it item by item"
        )),
        (None, true) => Some(format!(
            "{id} can answer with {media_type} or another success content type, so the client writes it as a call that reads the whole body, not as a stream"
        )),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DataFormat {
    Json,
    Text,
    Auto,
}

impl DataFormat {
    fn literal(self) -> &'static str {
        match self {
            Self::Json => "'json'",
            Self::Text => "'text'",
            Self::Auto => "'auto'",
        }
    }
}

fn data_format(schema: &SchemaNode, schemas: &SchemaMap) -> DataFormat {
    match resolve(schema, schemas) {
        SchemaNode::Unknown { .. } => DataFormat::Auto,
        SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
            let mut formats = items.iter().map(|item| data_format(item, schemas));
            let first = formats.next().unwrap_or(DataFormat::Auto);
            if formats.all(|format| format == first) {
                first
            } else {
                DataFormat::Auto
            }
        }
        SchemaNode::AllOf { items, .. } => items
            .iter()
            .map(|item| data_format(item, schemas))
            .find(|format| *format != DataFormat::Auto)
            .unwrap_or(DataFormat::Auto),
        resolved if is_text(resolved, schemas) => DataFormat::Text,
        _ => DataFormat::Json,
    }
}

#[derive(Clone, Default)]
struct EventShape {
    fields: IndexSet<String>,
    formats: Vec<(Vec<String>, DataFormat)>,
}

fn event_names(schema: &SchemaNode, schemas: &SchemaMap) -> Vec<String> {
    match resolve(schema, schemas) {
        SchemaNode::Enum { values, .. } => values
            .iter()
            .filter_map(|value| match value {
                EnumValue::String(name) => Some(name.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn event_shape(schema: &SchemaNode, schemas: &SchemaMap) -> Option<EventShape> {
    match resolve(schema, schemas) {
        SchemaNode::Object { properties, .. } => {
            if !properties
                .keys()
                .all(|name| EVENT_FIELDS.contains(&name.as_str()))
            {
                return None;
            }
            let names = properties
                .get("event")
                .map(|event| event_names(event, schemas))
                .unwrap_or_default();
            let format = properties
                .get("data")
                .map_or(DataFormat::Auto, |data| data_format(data, schemas));
            Some(EventShape {
                fields: properties.keys().cloned().collect(),
                formats: vec![(names, format)],
            })
        }
        SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
            let mut whole = EventShape::default();
            for item in items {
                let shape = event_shape(item, schemas)?;
                whole.fields.extend(shape.fields);
                whole.formats.extend(shape.formats);
            }
            Some(whole)
        }
        SchemaNode::AllOf { items, .. } => {
            let mut whole = EventShape::default();
            for item in items {
                let shape = event_shape(item, schemas)?;
                whole.fields.extend(shape.fields);
                let informative = shape
                    .formats
                    .iter()
                    .any(|(names, format)| !names.is_empty() || *format != DataFormat::Auto);
                if whole.formats.is_empty() {
                    whole.formats = shape.formats;
                } else if informative {
                    whole.formats = vec![(Vec::new(), DataFormat::Auto)];
                }
            }
            Some(whole)
        }
        _ => None,
    }
}

fn formats_literal(formats: &[(Vec<String>, DataFormat)]) -> String {
    let mut by_name: IndexMap<&str, DataFormat> = IndexMap::new();
    for (names, format) in formats {
        for name in names {
            by_name
                .entry(name)
                .and_modify(|seen| {
                    if seen != format {
                        *seen = DataFormat::Auto;
                    }
                })
                .or_insert(*format);
        }
    }
    let first = formats
        .first()
        .map_or(DataFormat::Auto, |(_, format)| *format);
    if formats.iter().all(|(_, format)| *format == first) {
        return first.literal().to_string();
    }
    if by_name.is_empty() || formats.iter().any(|(names, _)| names.is_empty()) {
        return DataFormat::Auto.literal().to_string();
    }
    let entries: Vec<String> = by_name
        .iter()
        .map(|(name, format)| format!("{}: {}", object_key(name), format.literal()))
        .collect();
    format!("{{ {} }}", entries.join(", "))
}

enum Format {
    JsonLines,
    Payload(String),
    Event(String),
}

pub(crate) struct OperationStream<'a> {
    pub item: Option<&'a SchemaNode>,
    pub item_name: String,
    format: Format,
}

pub(crate) fn item_slot(index: usize) -> Slot {
    Slot::operation(index, "stream item type")
}

impl<'a> OperationStream<'a> {
    pub fn new(
        operation: &'a OperationNode,
        index: usize,
        naming: &Naming,
        schemas: &'a SchemaMap,
    ) -> Option<Self> {
        let content = streamed_content(operation).filter(|_| !has_no_body(operation))?;
        let item = content
            .schema
            .as_ref()
            .map(|schema| match resolve(schema, schemas) {
                SchemaNode::Array { items, .. } => items,
                _ => schema,
            });
        let format = if content.media_type().essence() != EVENT_STREAM {
            Format::JsonLines
        } else {
            let event = item
                .and_then(|item| event_shape(item, schemas))
                .filter(|shape| shape.fields.contains("event") || shape.fields.contains("data"));
            match event {
                Some(shape) => Format::Event(formats_literal(&shape.formats)),
                None => {
                    let format = item.map_or(DataFormat::Auto, |item| data_format(item, schemas));
                    Format::Payload(format.literal().to_string())
                }
            }
        };
        Some(Self {
            item,
            item_name: format!(
                "{}StreamItem{}",
                naming.operation_type_base(&operation.operation_id),
                naming.dedupe(&item_slot(index))
            ),
            format,
        })
    }

    pub fn is_json_lines(&self) -> bool {
        matches!(self.format, Format::JsonLines)
    }

    pub fn item_type(&self, expression: &str) -> String {
        match self.format {
            Format::JsonLines => expression.to_string(),
            Format::Payload(_) => format!("ServerSentEvent<{expression}>"),
            Format::Event(_) => format!("TypedEvent<{expression}>"),
        }
    }

    pub fn item_import(&self) -> Option<&'static str> {
        match self.format {
            Format::JsonLines => None,
            Format::Payload(_) => Some("ServerSentEvent"),
            Format::Event(_) => Some("TypedEvent"),
        }
    }

    pub fn settings(&self) -> Vec<String> {
        let mut settings = match &self.format {
            Format::JsonLines => vec![format!("format: {}", quote("jsonLines"))],
            Format::Payload(data) | Format::Event(data) => {
                let typed = if matches!(self.format, Format::Event(_)) {
                    "event"
                } else {
                    "data"
                };
                vec![
                    format!("format: {}", quote("events")),
                    format!("typed: {}", quote(typed)),
                    format!("data: {data}"),
                    "terminator".to_string(),
                ]
            }
        };
        settings.push("signal: config.signal".to_string());
        settings
    }
}
