use schemars::JsonSchema;
use serde::{Deserialize, Deserializer};
use serde_json::Number;

use specmint::error::{Error, Result};
use specmint::naming::quote;

const DEFAULT_PLACEHOLDER: &str = "{default}";

const OPERATION_ID_PLACEHOLDER: &str = "{operationId}";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum KeyPreset {
    #[default]
    Url,
    OperationId,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "a key entry is a string, a number or a boolean")]
pub enum KeyEntry {
    Text(String),
    Number(Number),
    Boolean(bool),
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "a key prefix is a string, a number or a boolean, or a list of them"
)]
pub enum KeyPrefix {
    Entry(KeyEntry),
    Entries(Vec<KeyEntry>),
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct KeyOptions {
    #[serde(default)]
    pub preset: KeyPreset,
    #[serde(default, deserialize_with = "not_null")]
    pub prefix: Option<KeyPrefix>,
    #[serde(default, deserialize_with = "not_null")]
    pub template: Option<Vec<KeyEntry>>,
}

pub(crate) fn not_null<'de, D, T>(deserializer: D) -> std::result::Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum KeyPart {
    Default,
    OperationId,
    Literal(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyFormat {
    pub preset: KeyPreset,
    parts: Vec<KeyPart>,
}

impl Default for KeyFormat {
    fn default() -> Self {
        Self {
            preset: KeyPreset::Url,
            parts: vec![KeyPart::Default],
        }
    }
}

impl KeyFormat {
    pub fn from_options(plugin: &str, option: &str, options: &KeyOptions) -> Result<Self> {
        let at = format!("plugins.{plugin}.{option}");
        let mut parts = prefix_parts(&at, options.prefix.as_ref())?;
        match &options.template {
            None => parts.push(KeyPart::Default),
            Some(template) => parts.extend(template_parts(&at, template)?),
        }
        Ok(Self {
            preset: options.preset,
            parts,
        })
    }

    pub fn holds_operation_id(&self) -> bool {
        self.preset == KeyPreset::OperationId || self.parts.contains(&KeyPart::OperationId)
    }

    pub fn source(&self, url: &str, operation_id: &str) -> String {
        match self.preset {
            KeyPreset::Url => format!("url: {}", quote(url)),
            KeyPreset::OperationId => format!("operationId: {}", quote(operation_id)),
        }
    }

    pub fn array(&self, operation_id: &str, default: &[String]) -> String {
        let entries: Vec<String> = self
            .parts
            .iter()
            .flat_map(|part| match part {
                KeyPart::Default => default.to_vec(),
                KeyPart::OperationId => vec![quote(operation_id)],
                KeyPart::Literal(literal) => vec![literal.clone()],
            })
            .collect();
        format!("[{}]", entries.join(", "))
    }
}

fn prefix_parts(at: &str, prefix: Option<&KeyPrefix>) -> Result<Vec<KeyPart>> {
    let (entries, listed) = match prefix {
        None => return Ok(Vec::new()),
        Some(KeyPrefix::Entry(entry)) => (std::slice::from_ref(entry), false),
        Some(KeyPrefix::Entries(entries)) => (entries.as_slice(), true),
    };
    if entries.is_empty() {
        return Err(Error::config(format!(
            "{at}.prefix is an empty list, but it holds the entries every key starts with"
        )));
    }
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let here = if listed {
                format!("{at}.prefix[{index}]")
            } else {
                format!("{at}.prefix")
            };
            match part(&here, entry)? {
                KeyPart::Literal(literal) => Ok(KeyPart::Literal(literal)),
                KeyPart::Default | KeyPart::OperationId => Err(Error::config(format!(
                    "{here} is a placeholder, which only {at}.template can hold"
                ))),
            }
        })
        .collect()
}

fn template_parts(at: &str, template: &[KeyEntry]) -> Result<Vec<KeyPart>> {
    let parts = template
        .iter()
        .enumerate()
        .map(|(index, entry)| part(&format!("{at}.template[{index}]"), entry))
        .collect::<Result<Vec<KeyPart>>>()?;
    let defaults = parts
        .iter()
        .filter(|part| **part == KeyPart::Default)
        .count();
    if defaults != 1 {
        return Err(Error::config(format!(
            "{at}.template must hold `{DEFAULT_PLACEHOLDER}` exactly once, since it stands for the entries that tell operations apart, but it holds it {defaults} times"
        )));
    }
    Ok(parts)
}

fn part(at: &str, entry: &KeyEntry) -> Result<KeyPart> {
    let text = match entry {
        KeyEntry::Number(number) => return Ok(KeyPart::Literal(number.to_string())),
        KeyEntry::Boolean(value) => return Ok(KeyPart::Literal(value.to_string())),
        KeyEntry::Text(text) => text,
    };
    if text.trim().is_empty() {
        return Err(Error::config(format!("{at} is empty")));
    }
    if text == DEFAULT_PLACEHOLDER {
        return Ok(KeyPart::Default);
    }
    if text == OPERATION_ID_PLACEHOLDER {
        return Ok(KeyPart::OperationId);
    }
    if let Some(placeholder) = [DEFAULT_PLACEHOLDER, OPERATION_ID_PLACEHOLDER]
        .into_iter()
        .find(|placeholder| text.contains(placeholder))
    {
        return Err(Error::config(format!(
            "{at} is `{text}`, but `{placeholder}` is replaced only when it is a whole entry"
        )));
    }
    if is_placeholder(text) {
        return Err(Error::config(format!(
            "{at}: `{text}` is not a key placeholder (`{DEFAULT_PLACEHOLDER}`, `{OPERATION_ID_PLACEHOLDER}`)"
        )));
    }
    Ok(KeyPart::Literal(quote(text)))
}

fn is_placeholder(text: &str) -> bool {
    text.strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
        .is_some_and(|name| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}
