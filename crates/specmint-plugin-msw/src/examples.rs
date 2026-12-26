use indexmap::{IndexMap, IndexSet};
use regex::Regex;
use serde_json::Value;
use specmint::adapter::{
    Constraints, EnumValue, LengthBounds, NumberBounds, PrimitiveKind, SchemaMap, SchemaNode,
};

const MAX_DEPTH: usize = 64;

pub fn mismatch(value: &Value, schema: &SchemaNode, schemas: &SchemaMap) -> Option<String> {
    check(value, schema, schemas, "$", 0)
}

fn check(
    value: &Value,
    schema: &SchemaNode,
    schemas: &SchemaMap,
    path: &str,
    depth: usize,
) -> Option<String> {
    if depth > MAX_DEPTH {
        return None;
    }
    if value.is_null() && nullable(schema) {
        return None;
    }
    match schema {
        SchemaNode::Ref { name } => schemas
            .get(name)
            .and_then(|target| check(value, target, schemas, path, depth + 1)),
        SchemaNode::Unknown { .. } => None,
        SchemaNode::Primitive {
            primitive,
            format,
            constraints,
            ..
        } => {
            let (fits, expected) = match primitive {
                PrimitiveKind::String => (value.is_string(), "a string"),
                PrimitiveKind::Number => (value.is_number(), "a number"),
                PrimitiveKind::Integer => (
                    value.as_f64().is_some_and(|number| number.fract() == 0.0),
                    "an integer",
                ),
                PrimitiveKind::Boolean => (value.is_boolean(), "a boolean"),
                PrimitiveKind::Null => (value.is_null(), "null"),
            };
            if !fits {
                return Some(format!("`{path}` should be {expected}"));
            }
            let broken = match value {
                Value::String(text) => broken_string_rule(text, format.as_deref(), constraints),
                Value::Number(number) => number
                    .as_f64()
                    .and_then(|number| broken_number_rule(number, &constraints.number)),
                _ => None,
            };
            broken.map(|rule| format!("`{path}` should {rule}"))
        }
        SchemaNode::Enum { values, .. } => {
            let fits = values.iter().any(|allowed| enum_matches(allowed, value));
            (!fits).then(|| {
                let allowed: Vec<String> = values.iter().map(EnumValue::literal).collect();
                format!("`{path}` should be one of {}", allowed.join(", "))
            })
        }
        SchemaNode::Array { items, length, .. } => {
            let Some(entries) = value.as_array() else {
                return Some(format!("`{path}` should be an array"));
            };
            if let Some(rule) = broken_length_rule(entries.len(), length, "items") {
                return Some(format!("`{path}` should {rule}"));
            }
            entries.iter().enumerate().find_map(|(index, entry)| {
                check(
                    entry,
                    items,
                    schemas,
                    &format!("{path}[{index}]"),
                    depth + 1,
                )
            })
        }
        SchemaNode::Object {
            properties,
            required,
            additional_properties,
            ..
        } => {
            let Some(fields) = value.as_object() else {
                return Some(format!("`{path}` should be an object"));
            };
            if let Some(missing) = required.iter().find(|name| !fields.contains_key(*name)) {
                return Some(format!("`{path}` is missing `{missing}`"));
            }
            fields.iter().find_map(|(name, field)| {
                let schema = properties.get(name).or(additional_properties.as_deref())?;
                check(field, schema, schemas, &format!("{path}.{name}"), depth + 1)
            })
        }
        SchemaNode::AllOf { items, .. } => items
            .iter()
            .find_map(|item| check(value, item, schemas, path, depth + 1)),
        SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
            let fits = items
                .iter()
                .any(|item| check(value, item, schemas, path, depth + 1).is_none());
            (!fits).then(|| format!("`{path}` matches none of its union members"))
        }
    }
}

pub struct Typing {
    pub ts_enums: bool,
    pub required_keys: bool,
}

pub fn needs_assertion(
    value: &Value,
    schema: &SchemaNode,
    schemas: &SchemaMap,
    typing: &Typing,
) -> bool {
    let members = Members::of(schema, schemas);
    if members.discriminated || (typing.ts_enums && members.enumerated) {
        return true;
    }
    match value {
        Value::Array(entries) => members.items.iter().any(|items| {
            entries
                .iter()
                .any(|entry| needs_assertion(entry, items, schemas, typing))
        }),
        Value::Object(fields) => fields.iter().any(|(name, field)| {
            let declared: Vec<&SchemaNode> = members
                .objects
                .iter()
                .filter_map(|(properties, additional)| properties.get(name).or(*additional))
                .collect();
            let undeclared = declared.is_empty()
                && !members.open
                && members
                    .objects
                    .iter()
                    .any(|(properties, _)| !properties.is_empty());
            undeclared
                || declared
                    .iter()
                    .any(|schema| needs_assertion(field, schema, schemas, typing))
        }),
        _ => false,
    }
}

pub fn literal(value: &Value, schema: &SchemaNode, schemas: &SchemaMap, typing: &Typing) -> String {
    if !typing.required_keys {
        return value.to_string();
    }
    let members = Members::of(schema, schemas);
    match value {
        Value::Array(entries) => {
            let entries: Vec<String> = entries
                .iter()
                .map(|entry| match members.items.first() {
                    Some(items) => literal(entry, items, schemas, typing),
                    None => entry.to_string(),
                })
                .collect();
            format!("[{}]", entries.join(","))
        }
        Value::Object(fields) => {
            let mut entries: Vec<String> = fields
                .iter()
                .map(|(name, field)| {
                    let schema = members
                        .objects
                        .iter()
                        .find_map(|(properties, additional)| properties.get(name).or(*additional));
                    let field = match schema {
                        Some(schema) => literal(field, schema, schemas, typing),
                        None => field.to_string(),
                    };
                    format!("{}:{field}", Value::from(name.as_str()))
                })
                .collect();
            let omitted: IndexSet<&String> = members
                .objects
                .iter()
                .flat_map(|(properties, _)| properties.keys())
                .filter(|name| !fields.contains_key(name.as_str()))
                .collect();
            entries.extend(
                omitted
                    .iter()
                    .map(|name| format!("{}:undefined", Value::from(name.as_str()))),
            );
            format!("{{{}}}", entries.join(","))
        }
        _ => value.to_string(),
    }
}

#[derive(Default)]
struct Members<'a> {
    objects: Vec<(&'a IndexMap<String, SchemaNode>, Option<&'a SchemaNode>)>,
    items: Vec<&'a SchemaNode>,
    open: bool,
    enumerated: bool,
    discriminated: bool,
}

impl<'a> Members<'a> {
    fn of(schema: &'a SchemaNode, schemas: &'a SchemaMap) -> Self {
        let mut members = Self::default();
        members.add(schema, schemas, 0);
        members
    }

    fn add(&mut self, schema: &'a SchemaNode, schemas: &'a SchemaMap, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        match schema {
            SchemaNode::Ref { name } => {
                if let Some(target) = schemas.get(name) {
                    self.add(target, schemas, depth + 1);
                }
            }
            SchemaNode::Object {
                properties,
                additional_properties,
                ..
            } => self
                .objects
                .push((properties, additional_properties.as_deref())),
            SchemaNode::Array { items, .. } => self.items.push(items),
            SchemaNode::Enum { .. } => self.enumerated = true,
            SchemaNode::Unknown { .. } => self.open = true,
            SchemaNode::Primitive { .. } => {}
            SchemaNode::AllOf { items, .. } => {
                for item in items {
                    self.add(item, schemas, depth + 1);
                }
            }
            SchemaNode::OneOf {
                items,
                discriminator,
                ..
            }
            | SchemaNode::AnyOf {
                items,
                discriminator,
                ..
            } => {
                self.discriminated |= discriminator.is_some();
                for item in items {
                    self.add(item, schemas, depth + 1);
                }
            }
        }
    }
}

fn broken_string_rule(
    text: &str,
    format: Option<&str>,
    constraints: &Constraints,
) -> Option<String> {
    let format_rule = match format {
        Some("date") if !is_date(text) => Some("be a date"),
        Some("date-time") if !is_date_time(text) => Some("be a date-time"),
        Some("email") if !matches(r"^[^@\s]+@[^@\s]+$", text) => Some("be an email"),
        Some("uuid")
            if !matches(
                r"^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$",
                text,
            ) =>
        {
            Some("be a uuid")
        }
        _ => None,
    };
    if let Some(rule) = format_rule {
        return Some(rule.to_string());
    }
    if let Some(pattern) = &constraints.pattern
        && Regex::new(pattern).is_ok_and(|regex| !regex.is_match(text))
    {
        return Some(format!("match `{pattern}`"));
    }
    broken_length_rule(text.chars().count(), &constraints.length, "characters")
}

fn broken_length_rule(count: usize, length: &LengthBounds, unit: &str) -> Option<String> {
    if let Some(min) = length.min.filter(|min| count < *min as usize) {
        return Some(format!("have at least {min} {unit}"));
    }
    length
        .max
        .filter(|max| count > *max as usize)
        .map(|max| format!("have at most {max} {unit}"))
}

fn broken_number_rule(number: f64, bounds: &NumberBounds) -> Option<String> {
    if let Some(min) = bounds.minimum.filter(|min| number < *min) {
        return Some(format!("be at least {min}"));
    }
    if let Some(max) = bounds.maximum.filter(|max| number > *max) {
        return Some(format!("be at most {max}"));
    }
    if let Some(over) = bounds.exclusive_minimum.filter(|over| number <= *over) {
        return Some(format!("be greater than {over}"));
    }
    if let Some(under) = bounds.exclusive_maximum.filter(|under| number >= *under) {
        return Some(format!("be less than {under}"));
    }
    bounds
        .multiple_of
        .filter(|step| {
            let ratio = number / step;
            (ratio - ratio.round()).abs() > 1e-9 * ratio.abs().max(1.0)
        })
        .map(|step| format!("be a multiple of {step}"))
}

fn matches(pattern: &str, text: &str) -> bool {
    Regex::new(pattern).is_ok_and(|regex| regex.is_match(text))
}

fn is_date(text: &str) -> bool {
    if !matches(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}$", text) {
        return false;
    }
    let mut parts = text.split('-').filter_map(|part| part.parse::<u32>().ok());
    let (Some(year), Some(month), Some(day)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

fn is_date_time(text: &str) -> bool {
    text.split_once(['T', 't']).is_some_and(|(date, time)| {
        is_date(date)
            && matches(
                r"^([01][0-9]|2[0-3]):[0-5][0-9]:([0-5][0-9]|60)(\.[0-9]+)?([Zz]|[+-]([01][0-9]|2[0-3]):[0-5][0-9])$",
                time,
            )
    })
}

fn nullable(schema: &SchemaNode) -> bool {
    match schema {
        SchemaNode::Object { nullable, .. }
        | SchemaNode::Array { nullable, .. }
        | SchemaNode::Enum { nullable, .. }
        | SchemaNode::Primitive { nullable, .. }
        | SchemaNode::AllOf { nullable, .. }
        | SchemaNode::OneOf { nullable, .. }
        | SchemaNode::AnyOf { nullable, .. } => *nullable,
        SchemaNode::Ref { .. } | SchemaNode::Unknown { .. } => false,
    }
}

fn enum_matches(allowed: &EnumValue, value: &Value) -> bool {
    match (allowed, value) {
        (EnumValue::String(allowed), Value::String(value)) => allowed == value,
        (EnumValue::Number(allowed), Value::Number(value)) => value.as_f64() == Some(*allowed),
        (EnumValue::Bool(allowed), Value::Bool(value)) => allowed == value,
        (EnumValue::Null, Value::Null) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::mismatch;
    use serde_json::json;
    use specmint::adapter::{SchemaMap, SchemaNode};

    fn schemas() -> SchemaMap {
        serde_json::from_value(json!({
            "Pet": {
                "kind": "object",
                "properties": {
                    "id": { "kind": "primitive", "primitive": "integer", "format": null, "nullable": false, "description": null },
                    "status": { "kind": "enum", "values": ["available", "sold"], "nullable": false, "description": null },
                    "tags": { "kind": "array", "items": { "kind": "primitive", "primitive": "string", "format": null, "nullable": false, "description": null }, "nullable": true, "description": null }
                },
                "required": ["id"],
                "additional_properties": null,
                "nullable": false,
                "description": null
            }
        }))
        .unwrap()
    }

    fn pet() -> SchemaNode {
        SchemaNode::Ref { name: "Pet".into() }
    }

    #[test]
    fn a_matching_example_has_no_mismatch() {
        let value = json!({ "id": 1, "status": "sold", "tags": null, "extra": true });
        assert_eq!(mismatch(&value, &pet(), &schemas()), None);
    }

    #[test]
    fn a_mismatch_names_the_path_and_what_was_expected() {
        let schemas = schemas();
        for (value, reason) in [
            (json!({ "status": "sold" }), "`$` is missing `id`"),
            (json!({ "id": 1.5 }), "`$.id` should be an integer"),
            (
                json!({ "id": 1, "status": "lost" }),
                "`$.status` should be one of 'available', 'sold'",
            ),
            (
                json!({ "id": 1, "tags": [1] }),
                "`$.tags[0]` should be a string",
            ),
            (json!([1]), "`$` should be an object"),
        ] {
            assert_eq!(
                mismatch(&value, &pet(), &schemas).as_deref(),
                Some(reason),
                "{value}"
            );
        }
    }
}
