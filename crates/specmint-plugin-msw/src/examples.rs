use serde_json::Value;
use specmint::adapter::{EnumValue, PrimitiveKind, SchemaMap, SchemaNode};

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
        SchemaNode::Primitive { primitive, .. } => {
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
            (!fits).then(|| format!("`{path}` should be {expected}"))
        }
        SchemaNode::Enum { values, .. } => {
            let fits = values.iter().any(|allowed| enum_matches(allowed, value));
            (!fits).then(|| {
                let allowed: Vec<String> = values.iter().map(EnumValue::literal).collect();
                format!("`{path}` should be one of {}", allowed.join(", "))
            })
        }
        SchemaNode::Array { items, .. } => {
            let Some(entries) = value.as_array() else {
                return Some(format!("`{path}` should be an array"));
            };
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
