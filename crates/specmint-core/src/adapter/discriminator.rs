use indexmap::IndexMap;

use crate::adapter::model::*;

#[derive(Debug, Clone, PartialEq)]
pub enum MemberTag {
    Free,
    Narrow(Vec<EnumValue>),
    Conflict(Vec<EnumValue>),
}

impl Discriminator {
    pub fn member_tag(&self, member: &SchemaNode, schemas: &SchemaMap) -> MemberTag {
        let SchemaNode::Ref { name } = member else {
            return MemberTag::Free;
        };
        let property = self.property_name.as_str();
        if !resolve(name, schemas).is_some_and(|target| is_object_like(target, schemas)) {
            return MemberTag::Free;
        }
        let fixed = fixed_values(member, property, schemas);
        let required = requires_property(member, property, schemas);
        let kind = property_kind(member, property, schemas);
        let mapped = self.values_for(name, kind);
        let Some(fixed) = fixed else {
            return MemberTag::Narrow(if mapped.is_empty() {
                vec![typed_value(name, kind)]
            } else {
                mapped
            });
        };
        let allowed: Vec<EnumValue> = if mapped.is_empty() {
            fixed.clone()
        } else {
            mapped
                .iter()
                .filter(|value| fixed.contains(value))
                .cloned()
                .collect()
        };
        if allowed.is_empty() {
            MemberTag::Conflict(mapped)
        } else if allowed.len() == fixed.len() && required {
            MemberTag::Free
        } else {
            MemberTag::Narrow(allowed)
        }
    }

    pub(crate) fn values_for(
        &self,
        schema_name: &str,
        kind: Option<PrimitiveKind>,
    ) -> Vec<EnumValue> {
        let mut values = Vec::new();
        for (key, target) in &self.mapping {
            let value = typed_value(key, kind);
            if target == schema_name && !values.contains(&value) {
                values.push(value);
            }
        }
        values
    }
}

pub fn propagate_discriminators(mut spec: ParsedSpec) -> ParsedSpec {
    let mut targets: IndexMap<String, IndexMap<String, Vec<EnumValue>>> = IndexMap::new();
    for schema in spec_schemas(&spec) {
        collect_member_tags(schema, &spec.schemas, &mut targets);
    }
    for (name, properties) in targets {
        if let Some(schema) = spec.schemas.get_mut(&name) {
            for (property, values) in properties {
                pin_property(schema, &property, values);
            }
        }
    }
    spec
}

fn spec_schemas(spec: &ParsedSpec) -> impl Iterator<Item = &SchemaNode> {
    spec.schemas
        .values()
        .chain(spec.operations.iter().flat_map(|operation| {
            operation
                .parameters
                .iter()
                .map(|parameter| &parameter.schema)
                .chain(operation.request_body.iter())
                .chain(
                    operation
                        .request_content
                        .iter()
                        .filter_map(|content| content.schema.as_ref()),
                )
                .chain(operation.responses.values())
                .chain(
                    operation
                        .response_content
                        .values()
                        .flatten()
                        .filter_map(|content| content.schema.as_ref()),
                )
        }))
}

fn collect_member_tags(
    schema: &SchemaNode,
    schemas: &SchemaMap,
    targets: &mut IndexMap<String, IndexMap<String, Vec<EnumValue>>>,
) {
    match schema {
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
            if let Some(discriminator) = discriminator {
                for item in items {
                    let (SchemaNode::Ref { name }, MemberTag::Narrow(values)) =
                        (item, discriminator.member_tag(item, schemas))
                    else {
                        continue;
                    };
                    let merged = targets
                        .entry(name.clone())
                        .or_default()
                        .entry(discriminator.property_name.clone())
                        .or_default();
                    for value in values {
                        if !merged.contains(&value) {
                            merged.push(value);
                        }
                    }
                }
            }
            for item in items {
                collect_member_tags(item, schemas, targets);
            }
        }
        SchemaNode::AllOf { items, .. } => {
            for item in items {
                collect_member_tags(item, schemas, targets);
            }
        }
        SchemaNode::Object {
            properties,
            additional_properties,
            ..
        } => {
            for property in properties.values() {
                collect_member_tags(property, schemas, targets);
            }
            if let Some(additional) = additional_properties {
                collect_member_tags(additional, schemas, targets);
            }
        }
        SchemaNode::Array { items, .. } => collect_member_tags(items, schemas, targets),
        _ => {}
    }
}

pub(crate) fn pin_property(schema: &mut SchemaNode, property: &str, values: Vec<EnumValue>) {
    match schema {
        SchemaNode::Object {
            properties,
            required,
            ..
        } => {
            properties.insert(property.to_string(), tag_node(values));
            if !required.iter().any(|name| name == property) {
                required.push(property.to_string());
            }
        }
        SchemaNode::AllOf { items, .. } => items.push(tag_object(property, values)),
        SchemaNode::Ref { .. } => {
            let target = std::mem::replace(schema, SchemaNode::Unknown { description: None });
            *schema = SchemaNode::AllOf {
                items: vec![target, tag_object(property, values)],
                nullable: false,
            };
        }
        _ => {}
    }
}

fn tag_node(values: Vec<EnumValue>) -> SchemaNode {
    SchemaNode::Enum {
        values,
        nullable: false,
        description: None,
        is_const: true,
    }
}

fn tag_object(property: &str, values: Vec<EnumValue>) -> SchemaNode {
    SchemaNode::Object {
        properties: IndexMap::from([(property.to_string(), tag_node(values))]),
        required: vec![property.to_string()],
        readonly_properties: Vec::new(),
        writeonly_properties: Vec::new(),
        additional_properties: None,
        nullable: false,
        description: None,
    }
}

pub(crate) fn resolve<'s>(name: &str, schemas: &'s SchemaMap) -> Option<&'s SchemaNode> {
    let mut seen = Vec::new();
    let mut current = name;
    loop {
        let schema = schemas.get(current)?;
        match schema {
            SchemaNode::Ref { name } if !seen.contains(&name.as_str()) => {
                seen.push(current);
                current = name;
            }
            SchemaNode::Ref { .. } => return None,
            other => return Some(other),
        }
    }
}

pub(crate) fn is_object_like(schema: &SchemaNode, schemas: &SchemaMap) -> bool {
    object_like(schema, schemas, &mut Vec::new())
}

fn object_like<'s>(
    schema: &'s SchemaNode,
    schemas: &'s SchemaMap,
    seen: &mut Vec<&'s str>,
) -> bool {
    match schema {
        SchemaNode::Object { .. } | SchemaNode::Unknown { .. } => true,
        SchemaNode::Ref { name } => {
            if seen.contains(&name.as_str()) {
                return false;
            }
            seen.push(name);
            schemas
                .get(name)
                .is_some_and(|target| object_like(target, schemas, seen))
        }
        SchemaNode::AllOf { items, .. }
        | SchemaNode::OneOf { items, .. }
        | SchemaNode::AnyOf { items, .. } => {
            items.iter().any(|item| object_like(item, schemas, seen))
        }
        SchemaNode::Array { .. } | SchemaNode::Enum { .. } | SchemaNode::Primitive { .. } => false,
    }
}

pub(crate) fn fixed_values(
    schema: &SchemaNode,
    property: &str,
    schemas: &SchemaMap,
) -> Option<Vec<EnumValue>> {
    fixed(schema, property, schemas, &mut Vec::new())
}

fn fixed<'s>(
    schema: &'s SchemaNode,
    property: &str,
    schemas: &'s SchemaMap,
    seen: &mut Vec<&'s str>,
) -> Option<Vec<EnumValue>> {
    match schema {
        SchemaNode::Ref { name } => {
            if seen.contains(&name.as_str()) {
                return None;
            }
            seen.push(name);
            fixed(schemas.get(name)?, property, schemas, seen)
        }
        SchemaNode::Object { properties, .. } => {
            enum_values(properties.get(property)?, schemas, &mut Vec::new())
        }
        SchemaNode::AllOf { items, .. } => items
            .iter()
            .filter_map(|item| fixed(item, property, schemas, seen))
            .reduce(|left, right| {
                left.into_iter()
                    .filter(|value| right.contains(value))
                    .collect()
            }),
        SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
            let mut values: Vec<EnumValue> = Vec::new();
            for item in items.iter().filter(|item| !is_null(item)) {
                for value in fixed(item, property, schemas, seen)? {
                    if !values.contains(&value) {
                        values.push(value);
                    }
                }
            }
            (!values.is_empty()).then_some(values)
        }
        _ => None,
    }
}

fn enum_values<'s>(
    schema: &'s SchemaNode,
    schemas: &'s SchemaMap,
    seen: &mut Vec<&'s str>,
) -> Option<Vec<EnumValue>> {
    match schema {
        SchemaNode::Enum { values, .. } => Some(
            values
                .iter()
                .filter(|value| **value != EnumValue::Null)
                .cloned()
                .collect(),
        ),
        SchemaNode::Ref { name } => {
            if seen.contains(&name.as_str()) {
                return None;
            }
            seen.push(name);
            enum_values(schemas.get(name)?, schemas, seen)
        }
        SchemaNode::AllOf { items, .. } if items.len() == 1 => {
            enum_values(&items[0], schemas, seen)
        }
        _ => None,
    }
}

pub(crate) fn requires_property(schema: &SchemaNode, property: &str, schemas: &SchemaMap) -> bool {
    requires(schema, property, schemas, &mut Vec::new())
}

fn requires<'s>(
    schema: &'s SchemaNode,
    property: &str,
    schemas: &'s SchemaMap,
    seen: &mut Vec<&'s str>,
) -> bool {
    match schema {
        SchemaNode::Ref { name } => {
            if seen.contains(&name.as_str()) {
                return false;
            }
            seen.push(name);
            schemas
                .get(name)
                .is_some_and(|target| requires(target, property, schemas, seen))
        }
        SchemaNode::Object { required, .. } => required.iter().any(|name| name == property),
        SchemaNode::AllOf { items, .. } => items
            .iter()
            .any(|item| requires(item, property, schemas, seen)),
        SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
            let alternatives: Vec<&SchemaNode> =
                items.iter().filter(|item| !is_null(item)).collect();
            !alternatives.is_empty()
                && alternatives
                    .into_iter()
                    .all(|item| requires(item, property, schemas, seen))
        }
        _ => false,
    }
}

pub(crate) fn declares_property(schema: &SchemaNode, property: &str, schemas: &SchemaMap) -> bool {
    declared_property(schema, property, schemas).is_some()
}

pub fn declared_property<'s>(
    schema: &'s SchemaNode,
    property: &str,
    schemas: &'s SchemaMap,
) -> Option<&'s SchemaNode> {
    property_schema(schema, property, schemas, &mut Vec::new())
}

fn property_schema<'s>(
    schema: &'s SchemaNode,
    property: &str,
    schemas: &'s SchemaMap,
    seen: &mut Vec<&'s str>,
) -> Option<&'s SchemaNode> {
    match schema {
        SchemaNode::Ref { name } => {
            if seen.contains(&name.as_str()) {
                return None;
            }
            seen.push(name);
            property_schema(schemas.get(name)?, property, schemas, seen)
        }
        SchemaNode::Object { properties, .. } => properties.get(property),
        SchemaNode::AllOf { items, .. }
        | SchemaNode::OneOf { items, .. }
        | SchemaNode::AnyOf { items, .. } => items
            .iter()
            .find_map(|item| property_schema(item, property, schemas, seen)),
        _ => None,
    }
}

pub(crate) fn property_kind(
    schema: &SchemaNode,
    property: &str,
    schemas: &SchemaMap,
) -> Option<PrimitiveKind> {
    let found = property_schema(schema, property, schemas, &mut Vec::new())?;
    let found = match found {
        SchemaNode::Ref { name } => resolve(name, schemas)?,
        other => other,
    };
    match found {
        SchemaNode::Primitive { primitive, .. } => Some(*primitive),
        SchemaNode::Enum { values, .. } => values.iter().find_map(|value| match value {
            EnumValue::String(_) => Some(PrimitiveKind::String),
            EnumValue::Number(_) => Some(PrimitiveKind::Number),
            EnumValue::Bool(_) => Some(PrimitiveKind::Boolean),
            EnumValue::Null => None,
        }),
        _ => None,
    }
}

pub(crate) fn typed_value(key: &str, kind: Option<PrimitiveKind>) -> EnumValue {
    match kind {
        Some(PrimitiveKind::Integer | PrimitiveKind::Number) => match key.trim().parse::<f64>() {
            Ok(number) if !key.trim().is_empty() && number.is_finite() => EnumValue::Number(number),
            _ => EnumValue::String(key.to_string()),
        },
        Some(PrimitiveKind::Boolean) if key.eq_ignore_ascii_case("true") => EnumValue::Bool(true),
        Some(PrimitiveKind::Boolean) if key.eq_ignore_ascii_case("false") => EnumValue::Bool(false),
        _ => EnumValue::String(key.to_string()),
    }
}

fn is_null(schema: &SchemaNode) -> bool {
    matches!(
        schema,
        SchemaNode::Primitive {
            primitive: PrimitiveKind::Null,
            ..
        }
    )
}

pub(crate) fn narrow_inherited_children(
    schemas: &mut SchemaMap,
    bases: &IndexMap<String, Discriminator>,
) {
    let mut pins = Vec::new();
    for (name, schema) in schemas.iter() {
        let parents: Vec<&str> = match schema {
            SchemaNode::Ref { name } => vec![name.as_str()],
            SchemaNode::AllOf { items, .. } => items
                .iter()
                .filter_map(|item| match item {
                    SchemaNode::Ref { name } => Some(name.as_str()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        for parent in parents {
            let Some(base) = bases.get(parent).filter(|_| parent != name) else {
                continue;
            };
            let member = SchemaNode::Ref { name: name.clone() };
            if let MemberTag::Narrow(values) = base.member_tag(&member, schemas) {
                pins.push((name.clone(), base.property_name.clone(), values));
            }
        }
    }
    for (name, property, values) in pins {
        if let Some(schema) = schemas.get_mut(&name) {
            pin_property(schema, &property, values);
        }
    }
}
