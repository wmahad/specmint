use std::collections::HashMap;

use indexmap::IndexMap;

use crate::adapter::model::*;

#[derive(Debug, Clone, PartialEq)]
pub enum MemberTag {
    Free,
    Narrow(Vec<EnumValue>),
    Conflict(Vec<EnumValue>),
}

impl MemberTag {
    pub fn of(
        discriminator: Option<&Discriminator>,
        member: &SchemaNode,
        schemas: &SchemaMap,
    ) -> MemberTag {
        discriminator.map_or(MemberTag::Free, |discriminator| {
            discriminator.member_tag(member, schemas)
        })
    }
}

pub fn object_allows_null(schema: &SchemaNode, schemas: &SchemaMap) -> bool {
    allows_null_within(schema, schemas, &mut HashMap::new())
}

fn allows_null_within<'s>(
    schema: &'s SchemaNode,
    schemas: &'s SchemaMap,
    known: &mut HashMap<&'s str, bool>,
) -> bool {
    match schema {
        SchemaNode::Ref { name } => {
            if let Some(allows) = known.get(name.as_str()) {
                return *allows;
            }
            known.insert(name, false);
            let allows = schemas
                .get(name)
                .is_some_and(|target| allows_null_within(target, schemas, known));
            known.insert(name, allows);
            allows
        }
        SchemaNode::Object { nullable, .. } => *nullable,
        SchemaNode::AllOf { items, nullable } => {
            *nullable
                || (!items.is_empty()
                    && items
                        .iter()
                        .all(|item| allows_null_within(item, schemas, known)))
        }
        _ => false,
    }
}

impl Discriminator {
    pub fn member_tag(&self, member: &SchemaNode, schemas: &SchemaMap) -> MemberTag {
        let property = self.property_name.as_str();
        let SchemaNode::Ref { name } = member else {
            return inline_tag(member, property, schemas);
        };
        let Some(target) = resolve(name, schemas).filter(|target| is_object_like(target, schemas))
        else {
            return MemberTag::Free;
        };
        let fixed = fixed_values(member, property, schemas);
        let required = requires_property(member, property, schemas);
        let kind = property_kind(member, property, schemas);
        let Some(fixed) = fixed else {
            if blocks_tag(target, property, schemas) {
                return MemberTag::Free;
            }
            let values = self.named_values(name, kind);
            return if values.is_empty() {
                MemberTag::Free
            } else {
                MemberTag::Narrow(values)
            };
        };
        let mapped = self.values_for(name, kind);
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

    pub(crate) fn maps_to(&self, schema_name: &str) -> bool {
        self.mapping.values().any(|target| target == schema_name)
    }

    fn named_values(&self, schema_name: &str, kind: Option<PrimitiveKind>) -> Vec<EnumValue> {
        if self.maps_to(schema_name) {
            self.values_for(schema_name, kind)
        } else {
            usable_value(schema_name, kind).into_iter().collect()
        }
    }

    pub(crate) fn values_for(
        &self,
        schema_name: &str,
        kind: Option<PrimitiveKind>,
    ) -> Vec<EnumValue> {
        let mut values = Vec::new();
        for (key, target) in &self.mapping {
            let Some(value) = usable_value(key, kind) else {
                continue;
            };
            if target == schema_name && !values.contains(&value) {
                values.push(value);
            }
        }
        values
    }
}

fn inline_tag(member: &SchemaNode, property: &str, schemas: &SchemaMap) -> MemberTag {
    if !matches!(member, SchemaNode::Object { .. } | SchemaNode::AllOf { .. }) {
        return MemberTag::Free;
    }
    match fixed_values(member, property, schemas) {
        Some(values) if !values.is_empty() => {
            if requires_property(member, property, schemas) {
                MemberTag::Free
            } else {
                MemberTag::Narrow(values)
            }
        }
        _ => MemberTag::Free,
    }
}

pub(crate) fn blocks_tag(target: &SchemaNode, property: &str, schemas: &SchemaMap) -> bool {
    matches!(target, SchemaNode::OneOf { .. } | SchemaNode::AnyOf { .. })
        || fixing_variant_inside(target, property, schemas, &mut Vec::new())
}

fn fixing_variant_inside<'s>(
    schema: &'s SchemaNode,
    property: &str,
    schemas: &'s SchemaMap,
    seen: &mut Vec<&'s str>,
) -> bool {
    match schema {
        SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
            items.iter().any(|item| {
                fixed_values(item, property, schemas).is_some()
                    || fixing_variant_inside(item, property, schemas, seen)
            })
        }
        SchemaNode::AllOf { items, .. } => items
            .iter()
            .any(|item| fixing_variant_inside(item, property, schemas, seen)),
        SchemaNode::Ref { name } => {
            if seen.contains(&name.as_str()) {
                return false;
            }
            seen.push(name);
            schemas
                .get(name)
                .is_some_and(|target| fixing_variant_inside(target, property, schemas, seen))
        }
        _ => false,
    }
}

pub fn propagate_discriminators(mut spec: ParsedSpec) -> ParsedSpec {
    let snapshot = spec.schemas.clone();
    let mut targets: IndexMap<String, IndexMap<String, Vec<EnumValue>>> = IndexMap::new();
    for schema in spec_schemas(&spec) {
        collect_member_tags(schema, &snapshot, &mut targets);
    }
    let children = descendants(&snapshot);
    for (name, properties) in &targets {
        if let Some(schema) = spec.schemas.get_mut(name) {
            for (property, values) in properties {
                let extending = children.get(name).map_or(&[][..], Vec::as_slice);
                if !rules_out_a_child(extending, property, values, &snapshot, &targets) {
                    pin_property(schema, property, values.clone());
                }
            }
        }
    }
    for schema in spec_schemas_mut(&mut spec) {
        pin_inline_members(schema, &snapshot);
    }
    spec
}

fn descendants(schemas: &SchemaMap) -> IndexMap<String, Vec<String>> {
    let mut found: IndexMap<String, Vec<String>> = IndexMap::new();
    for child in schemas.keys() {
        for parent in ancestors(child, schemas) {
            found.entry(parent).or_default().push(child.clone());
        }
    }
    found
}

fn rules_out_a_child(
    children: &[String],
    property: &str,
    values: &[EnumValue],
    schemas: &SchemaMap,
    targets: &IndexMap<String, IndexMap<String, Vec<EnumValue>>>,
) -> bool {
    children.iter().any(|child| {
        let member = SchemaNode::Ref {
            name: child.clone(),
        };
        targets
            .get(child)
            .and_then(|properties| properties.get(property))
            .cloned()
            .or_else(|| fixed_values(&member, property, schemas))
            .is_some_and(|own| !own.iter().any(|value| values.contains(value)))
    })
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

fn spec_schemas_mut(spec: &mut ParsedSpec) -> impl Iterator<Item = &mut SchemaNode> {
    spec.schemas
        .values_mut()
        .chain(spec.operations.iter_mut().flat_map(|operation| {
            operation
                .parameters
                .iter_mut()
                .map(|parameter| &mut parameter.schema)
                .chain(operation.request_body.iter_mut())
                .chain(
                    operation
                        .request_content
                        .iter_mut()
                        .filter_map(|content| content.schema.as_mut()),
                )
                .chain(operation.responses.values_mut())
                .chain(
                    operation
                        .response_content
                        .values_mut()
                        .flatten()
                        .filter_map(|content| content.schema.as_mut()),
                )
        }))
}

fn pin_inline_members(schema: &mut SchemaNode, schemas: &SchemaMap) {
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
            for item in items.iter_mut() {
                if !matches!(item, SchemaNode::Ref { .. })
                    && let MemberTag::Narrow(values) =
                        MemberTag::of(discriminator.as_ref(), item, schemas)
                    && let Some(discriminator) = discriminator
                {
                    pin_property(item, &discriminator.property_name, values);
                }
                pin_inline_members(item, schemas);
            }
        }
        SchemaNode::AllOf { items, .. } => {
            for item in items {
                pin_inline_members(item, schemas);
            }
        }
        SchemaNode::Object {
            properties,
            additional_properties,
            ..
        } => {
            for property in properties.values_mut() {
                pin_inline_members(property, schemas);
            }
            if let Some(additional) = additional_properties {
                pin_inline_members(additional, schemas);
            }
        }
        SchemaNode::Array { items, .. } => pin_inline_members(items, schemas),
        _ => {}
    }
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
        SchemaNode::OneOf { nullable, .. } | SchemaNode::AnyOf { nullable, .. } => {
            let outer = std::mem::replace(nullable, false);
            let union = std::mem::replace(schema, SchemaNode::Unknown { description: None });
            *schema = SchemaNode::AllOf {
                items: vec![union, tag_object(property, values)],
                nullable: outer,
            };
        }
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
        untyped: false,
        typeless: false,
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

pub fn fixed_values(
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

pub(crate) fn usable_value(key: &str, kind: Option<PrimitiveKind>) -> Option<EnumValue> {
    match kind {
        None | Some(PrimitiveKind::String) => Some(EnumValue::String(key.to_string())),
        Some(PrimitiveKind::Integer | PrimitiveKind::Number) => {
            let number = key.trim().parse::<f64>().ok()?;
            (!key.trim().is_empty() && number.is_finite()).then_some(EnumValue::Number(number))
        }
        Some(PrimitiveKind::Boolean) if key.eq_ignore_ascii_case("true") => {
            Some(EnumValue::Bool(true))
        }
        Some(PrimitiveKind::Boolean) if key.eq_ignore_ascii_case("false") => {
            Some(EnumValue::Bool(false))
        }
        Some(PrimitiveKind::Boolean | PrimitiveKind::Null) => None,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InheritedConflict {
    pub schema: String,
    pub property: String,
    pub bases: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DroppedValues {
    pub schema: String,
    pub property: String,
    pub values: Vec<EnumValue>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Inheritance {
    pub conflicts: Vec<InheritedConflict>,
    pub dropped: Vec<DroppedValues>,
}

pub(crate) fn ancestors(name: &str, schemas: &SchemaMap) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut pending = vec![name.to_string()];
    while let Some(current) = pending.pop() {
        let Some(schema) = schemas.get(&current) else {
            continue;
        };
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
            if parent != name && !found.iter().any(|seen| seen == parent) {
                found.push(parent.to_string());
                pending.push(parent.to_string());
            }
        }
    }
    found
}

type PinKey = (String, String);

struct OwnTag {
    values: Vec<EnumValue>,
    bases: Vec<String>,
}

pub(crate) fn narrow_inherited_children(
    schemas: &mut SchemaMap,
    bases: &IndexMap<String, Discriminator>,
) -> Inheritance {
    let mut own: IndexMap<PinKey, OwnTag> = IndexMap::new();
    let mut dead: Vec<PinKey> = Vec::new();
    let mut conflicts = Vec::new();
    let mut lineage: IndexMap<String, Vec<String>> = IndexMap::new();
    for name in schemas.keys() {
        let parents = ancestors(name, schemas);
        let member = SchemaNode::Ref { name: name.clone() };
        for parent in &parents {
            let Some(base) = bases.get(parent) else {
                continue;
            };
            let MemberTag::Narrow(values) = base.member_tag(&member, schemas) else {
                continue;
            };
            let key = (name.clone(), base.property_name.clone());
            if dead.contains(&key) {
                continue;
            }
            match own.get_mut(&key) {
                None => {
                    own.insert(
                        key,
                        OwnTag {
                            values,
                            bases: vec![parent.clone()],
                        },
                    );
                }
                Some(existing) => {
                    existing.bases.push(parent.clone());
                    existing.values.retain(|value| values.contains(value));
                    if existing.values.is_empty() {
                        conflicts.push(InheritedConflict {
                            schema: name.clone(),
                            property: key.1.clone(),
                            bases: existing.bases.clone(),
                        });
                        own.shift_remove(&key);
                        dead.push(key);
                    }
                }
            }
        }
        lineage.insert(name.clone(), parents);
    }
    let mut pins: IndexMap<PinKey, Vec<EnumValue>> = own
        .iter()
        .map(|(key, tag)| (key.clone(), tag.values.clone()))
        .collect();
    for ((child, property), tag) in &own {
        for parent in &lineage[child] {
            if bases
                .get(parent)
                .is_some_and(|base| &base.property_name == property)
            {
                continue;
            }
            let key = (parent.clone(), property.clone());
            if let Some(widened) = pins.get_mut(&key) {
                for value in &tag.values {
                    if !widened.contains(value) {
                        widened.push(value.clone());
                    }
                }
            }
        }
    }
    let dropped = pins
        .iter()
        .filter_map(|((name, property), values)| {
            let member = SchemaNode::Ref { name: name.clone() };
            let left_out: Vec<EnumValue> = fixed_values(&member, property, schemas)?
                .into_iter()
                .filter(|value| !values.contains(value))
                .collect();
            (!left_out.is_empty()).then(|| DroppedValues {
                schema: name.clone(),
                property: property.clone(),
                values: left_out,
            })
        })
        .collect();
    for ((name, property), values) in pins {
        if let Some(schema) = schemas.get_mut(&name) {
            pin_property(schema, &property, values);
        }
    }
    Inheritance { conflicts, dropped }
}
