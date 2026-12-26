use serde_json::Value;

use specmint::adapter::{EnumValue, PrimitiveKind, SchemaMap, SchemaNode};
use specmint::naming::{Naming, Slot};
use specmint_plugin_ts::{EnumShape, SchemaTypeNames, TypeStyles, merge_adjacent_allof_objects};

const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone)]
pub(crate) struct EnumMember {
    pub type_name: String,
    pub slot: Slot,
    pub expression: String,
    pub value: EnumValue,
}

#[derive(Debug, Clone)]
pub(crate) struct Field {
    name: String,
    optional: bool,
    ty: Ty,
}

#[derive(Debug, Clone)]
pub(crate) enum Ty {
    Any,
    Unknown,
    Null,
    Primitive(PrimitiveKind),
    Literal(EnumValue),
    Member(Box<EnumMember>),
    Array(Box<Ty>),
    Record(Box<Ty>),
    Object(Vec<Field>, Option<Box<Ty>>),
    Named(String, Box<Ty>),
    Union(Vec<Ty>),
    All(Vec<Ty>),
}

fn kind_of(value: &EnumValue) -> Option<PrimitiveKind> {
    match value {
        EnumValue::String(_) => Some(PrimitiveKind::String),
        EnumValue::Number(_) => Some(PrimitiveKind::Number),
        EnumValue::Bool(_) => Some(PrimitiveKind::Boolean),
        EnumValue::Null => None,
    }
}

fn is_numeric(kind: &PrimitiveKind) -> bool {
    matches!(kind, PrimitiveKind::Integer | PrimitiveKind::Number)
}

fn same_kind(left: &PrimitiveKind, right: &PrimitiveKind) -> bool {
    left == right || (is_numeric(left) && is_numeric(right))
}

fn union(mut types: Vec<Ty>) -> Ty {
    if types.len() == 1 {
        types.remove(0)
    } else {
        Ty::Union(types)
    }
}

fn nullable(ty: Ty, nullable: bool) -> Ty {
    if nullable {
        Ty::Union(vec![ty, Ty::Null])
    } else {
        ty
    }
}

impl Ty {
    pub fn is_any(&self) -> bool {
        match self {
            Self::Any => true,
            Self::Named(_, inner) => inner.is_any(),
            Self::Union(types) | Self::All(types) => types.iter().any(Self::is_any),
            _ => false,
        }
    }

    fn holds_null(&self) -> bool {
        match self {
            Self::Null | Self::Any | Self::Unknown => true,
            Self::Named(_, inner) => inner.holds_null(),
            Self::Union(types) => types.iter().any(Self::holds_null),
            _ => false,
        }
    }

    fn holds_name(&self, name: &str) -> bool {
        match self {
            Self::Named(other, _) => other == name,
            Self::Union(types) => types.iter().any(|ty| ty.holds_name(name)),
            _ => false,
        }
    }

    fn holds_literal(&self, value: &EnumValue) -> bool {
        match self {
            Self::Literal(other) => other == value,
            Self::Named(_, inner) => inner.holds_literal(value),
            Self::Union(types) => types.iter().any(|ty| ty.holds_literal(value)),
            _ => false,
        }
    }

    pub fn fits_in(&self, target: &Ty) -> bool {
        assignable(self, target, false)
    }

    pub fn is_number(&self) -> bool {
        match self {
            Self::Primitive(kind) => is_numeric(kind),
            Self::Named(_, inner) => inner.is_number(),
            Self::Union(types) => types
                .iter()
                .filter(|ty| !matches!(ty, Self::Null))
                .all(Self::is_number),
            _ => false,
        }
    }

    pub fn is_list(&self) -> bool {
        match self {
            Self::Array(_) | Self::Any | Self::Unknown | Self::Null => true,
            Self::Named(_, inner) => inner.is_list(),
            Self::Union(types) => types.iter().all(Self::is_list),
            Self::All(types) => types.iter().any(Self::is_list),
            _ => false,
        }
    }

    pub fn describe(&self) -> &'static str {
        match self {
            Self::Primitive(PrimitiveKind::Integer) => "an integer",
            Self::Primitive(PrimitiveKind::Number) => "a number",
            Self::Primitive(PrimitiveKind::String) => "a string",
            Self::Primitive(PrimitiveKind::Boolean) => "a boolean",
            Self::Primitive(PrimitiveKind::Null) | Self::Null => "null",
            Self::Literal(_) | Self::Member(_) => "an enum",
            Self::Array(_) => "an array",
            Self::Record(_) | Self::Object(..) => "an object",
            Self::Named(_, inner) => inner.describe(),
            Self::Union(types) => {
                let present: Vec<&Ty> = types
                    .iter()
                    .filter(|ty| !matches!(ty, Self::Null))
                    .collect();
                match present.as_slice() {
                    [] => "null",
                    [only] => only.describe(),
                    many if many
                        .iter()
                        .all(|ty| matches!(ty, Self::Literal(_) | Self::Member(_))) =>
                    {
                        "an enum"
                    }
                    _ => "a union",
                }
            }
            Self::All(_) => "a union",
            Self::Any | Self::Unknown => "of an unknown type",
        }
    }

    pub fn accepts(&self, value: &Value) -> bool {
        value.is_null() || accepts(value, self)
    }

    pub fn member(&self, value: &Value) -> Option<&EnumMember> {
        match self {
            Self::Member(member) => match (&member.value, value) {
                (EnumValue::String(expected), Value::String(value)) if expected == value => {
                    Some(member)
                }
                _ => None,
            },
            Self::Named(_, inner) => inner.member(value),
            Self::Union(types) => types.iter().find_map(|ty| ty.member(value)),
            _ => None,
        }
    }
}

fn assignable(source: &Ty, target: &Ty, nested: bool) -> bool {
    match (source, target) {
        (Ty::Any, _) | (_, Ty::Any | Ty::Unknown) => true,
        (Ty::Union(types), _) => types.iter().all(|ty| assignable(ty, target, nested)),
        (Ty::Null, _) => !nested || target.holds_null(),
        (_, Ty::All(types)) => types.iter().all(|ty| assignable(source, ty, nested)),
        (Ty::Named(name, inner), _) => target.holds_name(name) || assignable(inner, target, nested),
        (Ty::Primitive(PrimitiveKind::Boolean), Ty::Union(_))
            if target.holds_literal(&EnumValue::Bool(true))
                && target.holds_literal(&EnumValue::Bool(false)) =>
        {
            true
        }
        (_, Ty::Union(types)) => types.iter().any(|ty| assignable(source, ty, nested)),
        (_, Ty::Named(_, inner)) => assignable(source, inner, nested),
        (Ty::All(types), _) => types.iter().any(|ty| assignable(ty, target, nested)),
        (Ty::Primitive(left), Ty::Primitive(right)) => same_kind(left, right),
        (Ty::Primitive(kind), Ty::Member(member)) => {
            is_numeric(kind) && matches!(member.value, EnumValue::Number(_))
        }
        (Ty::Literal(left), Ty::Literal(right)) => left == right,
        (Ty::Literal(value), Ty::Primitive(kind)) => {
            kind_of(value).is_some_and(|own| same_kind(&own, kind))
        }
        (Ty::Member(left), Ty::Member(right)) => {
            left.type_name == right.type_name && left.value == right.value
        }
        (Ty::Member(member), Ty::Primitive(kind)) => {
            kind_of(&member.value).is_some_and(|own| same_kind(&own, kind))
        }
        (Ty::Array(left), Ty::Array(right)) | (Ty::Record(left), Ty::Record(right)) => {
            assignable(left, right, true)
        }
        (Ty::Record(value), Ty::Object(fields, index)) => {
            fields
                .iter()
                .all(|field| field.optional && assignable(value, &field.ty, true))
                && index
                    .as_ref()
                    .is_none_or(|index| assignable(value, index, true))
        }
        (Ty::Object(fields, index), Ty::Record(value)) => {
            fields
                .iter()
                .all(|field| assignable(&field.ty, value, true))
                && index
                    .as_ref()
                    .is_none_or(|index| assignable(index, value, true))
        }
        (Ty::Object(own, own_index), Ty::Object(fields, index)) => {
            fields.iter().all(
                |field| match own.iter().find(|other| other.name == field.name) {
                    Some(other) => {
                        (field.optional || !other.optional)
                            && assignable(&other.ty, &field.ty, true)
                    }
                    None => field.optional,
                },
            ) && index.as_ref().is_none_or(|index| {
                own.iter().all(|field| assignable(&field.ty, index, true))
                    && own_index
                        .as_ref()
                        .is_none_or(|own| assignable(own, index, true))
            })
        }
        _ => false,
    }
}

fn accepts(value: &Value, target: &Ty) -> bool {
    match target {
        Ty::Any | Ty::Unknown => true,
        Ty::Named(_, inner) => accepts(value, inner),
        Ty::Union(types) => types.iter().any(|ty| accepts(value, ty)),
        Ty::All(types) => types.iter().all(|ty| accepts(value, ty)),
        Ty::Null => value.is_null(),
        Ty::Primitive(kind) => match (kind, value) {
            (PrimitiveKind::Integer, Value::Number(number)) => number.is_i64() || number.is_u64(),
            (PrimitiveKind::Number, Value::Number(_)) => true,
            (PrimitiveKind::String, Value::String(_)) => true,
            (PrimitiveKind::Boolean, Value::Bool(_)) => true,
            _ => false,
        },
        Ty::Literal(expected) => matches_value(expected, value),
        Ty::Member(member) => value.is_number() && matches_value(&member.value, value),
        Ty::Array(item) => value
            .as_array()
            .is_some_and(|items| items.iter().all(|value| accepts(value, item))),
        Ty::Record(item) => value
            .as_object()
            .is_some_and(|entries| entries.values().all(|value| accepts(value, item))),
        Ty::Object(fields, index) => value.as_object().is_some_and(|entries| {
            fields
                .iter()
                .all(|field| field.optional || entries.contains_key(&field.name))
                && entries.iter().all(|(name, value)| {
                    match fields.iter().find(|field| &field.name == name) {
                        Some(field) => accepts(value, &field.ty),
                        None => index.as_ref().is_some_and(|index| accepts(value, index)),
                    }
                })
        }),
    }
}

fn matches_value(expected: &EnumValue, value: &Value) -> bool {
    match (expected, value) {
        (EnumValue::String(expected), Value::String(value)) => expected == value,
        (EnumValue::Number(expected), Value::Number(value)) => value.as_f64() == Some(*expected),
        (EnumValue::Bool(expected), Value::Bool(value)) => expected == value,
        (EnumValue::Null, Value::Null) => true,
        _ => false,
    }
}

pub(crate) struct Types<'s> {
    pub naming: &'s Naming,
    pub styles: &'s TypeStyles,
    pub schemas: &'s SchemaMap,
}

impl Types<'_> {
    pub fn of(&self, schema: &SchemaNode) -> Ty {
        self.convert(schema, &mut Vec::new())
    }

    pub fn ts_enum(
        &self,
        schema_name: &str,
        type_name: &str,
        slot: &Slot,
        values: &[EnumValue],
    ) -> Ty {
        let members = self
            .styles
            .enum_members(self.naming, schema_name, type_name, values);
        union(
            values
                .iter()
                .zip(members)
                .map(|(value, member)| {
                    let expression = if member.starts_with('\'') {
                        format!("{type_name}[{member}]")
                    } else {
                        format!("{type_name}.{member}")
                    };
                    Ty::Member(Box::new(EnumMember {
                        type_name: type_name.to_string(),
                        slot: slot.clone(),
                        expression,
                        value: value.clone(),
                    }))
                })
                .collect(),
        )
    }

    fn convert(&self, schema: &SchemaNode, seen: &mut Vec<String>) -> Ty {
        match schema {
            SchemaNode::Ref { name } => {
                let Some(target) = self.schemas.get(name) else {
                    return Ty::Unknown;
                };
                let names = SchemaTypeNames::new(self.naming, self.styles, self.schemas);
                if names.enum_shape(name) == Some(EnumShape::TsEnum)
                    && let SchemaNode::Enum {
                        values,
                        nullable: null,
                        ..
                    } = target
                {
                    let ty = self.ts_enum(
                        name,
                        &names.reference_type_name(name),
                        &Slot::Schema(name.clone()),
                        values,
                    );
                    return nullable(ty, *null);
                }
                if seen.contains(name) || seen.len() > MAX_DEPTH {
                    return Ty::Named(name.clone(), Box::new(Ty::Unknown));
                }
                seen.push(name.clone());
                let inner = self.convert(target, seen);
                seen.pop();
                Ty::Named(name.clone(), Box::new(inner))
            }
            SchemaNode::Primitive {
                primitive: PrimitiveKind::Null,
                ..
            } => Ty::Null,
            SchemaNode::Primitive {
                primitive,
                nullable: null,
                ..
            } => nullable(Ty::Primitive(*primitive), *null),
            SchemaNode::Enum {
                values,
                nullable: null,
                ..
            } => nullable(
                union(
                    values
                        .iter()
                        .map(|value| match value {
                            EnumValue::Null => Ty::Null,
                            other => Ty::Literal(other.clone()),
                        })
                        .collect(),
                ),
                *null,
            ),
            SchemaNode::Array {
                items,
                nullable: null,
                ..
            } => nullable(Ty::Array(Box::new(self.convert(items, seen))), *null),
            SchemaNode::Object {
                properties,
                required,
                additional_properties,
                nullable: null,
                ..
            } => {
                let additional = additional_properties.as_deref();
                let ty = if properties.is_empty() {
                    match additional {
                        None | Some(SchemaNode::Unknown { .. }) => Ty::Any,
                        Some(item) => Ty::Record(Box::new(self.convert(item, seen))),
                    }
                } else {
                    let fields: Vec<Field> = properties
                        .iter()
                        .map(|(name, property)| Field {
                            name: name.clone(),
                            optional: !required.contains(name),
                            ty: self.convert(property, seen),
                        })
                        .collect();
                    let index = additional.map(|item| {
                        let mut types = vec![self.convert(item, seen)];
                        types.extend(fields.iter().map(|field| field.ty.clone()));
                        Box::new(Ty::Union(types))
                    });
                    Ty::Object(fields, index)
                };
                nullable(ty, *null)
            }
            SchemaNode::AllOf {
                items,
                nullable: null,
            } => {
                if let [only] = items.as_slice() {
                    return nullable(self.convert(only, seen), *null);
                }
                let merged = merge_adjacent_allof_objects(items);
                let parts = merged.iter().map(|item| self.convert(item, seen)).collect();
                nullable(Ty::All(parts), *null)
            }
            SchemaNode::OneOf {
                items,
                nullable: null,
                ..
            }
            | SchemaNode::AnyOf {
                items,
                nullable: null,
                ..
            } => nullable(
                union(items.iter().map(|item| self.convert(item, seen)).collect()),
                *null,
            ),
            SchemaNode::Unknown { .. } => Ty::Any,
        }
    }

    pub fn leaf(&self, schema: &SchemaNode, path: &[String]) -> Option<Ty> {
        self.walk(schema, path, 0)
    }

    fn walk(&self, schema: &SchemaNode, path: &[String], depth: usize) -> Option<Ty> {
        if depth > MAX_DEPTH {
            return None;
        }
        let Some((first, rest)) = path.split_first() else {
            return Some(self.of(schema));
        };
        match schema {
            SchemaNode::Ref { name } => self.walk(self.schemas.get(name)?, path, depth + 1),
            SchemaNode::Unknown { .. } => Some(Ty::Any),
            SchemaNode::Object {
                properties,
                additional_properties,
                ..
            } => {
                let additional = additional_properties.as_deref();
                if properties.is_empty() {
                    return match additional {
                        None | Some(SchemaNode::Unknown { .. }) => Some(Ty::Any),
                        Some(item) => self.walk(item, rest, depth + 1),
                    };
                }
                if let Some(property) = properties.get(first) {
                    return self.walk(property, rest, depth + 1);
                }
                match additional? {
                    SchemaNode::Unknown { .. } => Some(Ty::Any),
                    item => std::iter::once(item)
                        .chain(properties.values())
                        .map(|schema| self.walk(schema, rest, depth + 1))
                        .collect::<Option<Vec<Ty>>>()
                        .map(Ty::Union),
                }
            }
            SchemaNode::AllOf { items, .. } => {
                if let [only] = items.as_slice() {
                    return self.walk(only, path, depth + 1);
                }
                let merged = merge_adjacent_allof_objects(items);
                if let [only] = merged.as_slice() {
                    return self.walk(only, path, depth + 1);
                }
                let mut found: Vec<Ty> = merged
                    .iter()
                    .filter_map(|item| self.walk(item, path, depth + 1))
                    .collect();
                match found.len() {
                    0 => None,
                    _ if found.iter().any(Ty::is_any) => Some(Ty::Any),
                    1 => found.pop(),
                    _ => Some(Ty::All(found)),
                }
            }
            SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
                let present: Vec<&SchemaNode> =
                    items.iter().filter(|item| !self.is_null(item)).collect();
                if present.iter().any(|item| self.of(item).is_any()) {
                    return Some(Ty::Any);
                }
                present
                    .into_iter()
                    .map(|item| self.walk(item, path, depth + 1))
                    .collect::<Option<Vec<Ty>>>()
                    .map(union)
            }
            _ => None,
        }
    }

    fn is_null(&self, schema: &SchemaNode) -> bool {
        matches!(self.of(schema), Ty::Null)
    }
}
