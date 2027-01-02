use std::collections::HashMap;

use specmint::adapter::{
    Constraints, EnumValue, LengthBounds, NumberBounds, ParsedSpec, PrimitiveKind, SchemaMap,
    SchemaNode, common_multiple,
};
use specmint::config::TypeMapping;
use specmint::cycles::{Cycles, resolve_ref_name};

use crate::faker_expr::{has_number, tightest_bounds};

const MOST_ALTERNATIVES: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum Shape<'a> {
    Null,
    Primitive {
        primitive: PrimitiveKind,
        format: Option<String>,
        constraints: Constraints,
    },
    Enum(Vec<EnumValue>),
    Array {
        items: Vec<&'a SchemaNode>,
        length: LengthBounds,
        components: Vec<&'a str>,
    },
    Object(Vec<&'a SchemaNode>),
}

#[derive(Debug, Clone, PartialEq)]
struct Alternative<'a> {
    shape: Shape<'a>,
    nullable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Combined<'a> {
    alternatives: Vec<Alternative<'a>>,
    pub conflict: Option<String>,
    members: usize,
    all_objects: bool,
    pub has_union: bool,
}

impl<'a> Combined<'a> {
    pub fn of(items: &'a [SchemaNode], nullable: bool, schemas: &'a SchemaMap) -> Option<Self> {
        combine(items, nullable, schemas, &mut Reading::default())
    }

    pub fn shapes(&self) -> Vec<&Shape<'a>> {
        let written: Vec<_> = self
            .alternatives
            .iter()
            .map(|alternative| &alternative.shape)
            .filter(|shape| **shape != Shape::Null)
            .collect();
        if written.is_empty() {
            vec![&Shape::Null]
        } else {
            written
        }
    }

    pub fn has_objects(&self) -> bool {
        self.shapes()
            .iter()
            .any(|shape| matches!(shape, Shape::Object(_)))
    }

    fn reached_through(mut self, name: &'a str, reference: &'a SchemaNode) -> Self {
        if let [
            Alternative {
                shape: Shape::Object(nodes),
                ..
            },
        ] = self.alternatives.as_mut_slice()
        {
            *nodes = vec![reference];
            self.all_objects = true;
        }
        for alternative in &mut self.alternatives {
            if let Shape::Array { components, .. } = &mut alternative.shape {
                components.push(name);
            }
        }
        self
    }

    pub fn is_only_objects(&self) -> bool {
        self.conflict.is_none() && self.all_objects && self.has_objects()
    }

    fn replaces_members(&self) -> bool {
        !self.is_only_objects() && (self.members > 1 || self.shapes() == [&Shape::Null])
    }

    fn allows_null(&self) -> bool {
        self.alternatives
            .iter()
            .any(|alternative| alternative.nullable)
    }

    pub fn only_member(
        &self,
        items: &'a [SchemaNode],
        schemas: &'a SchemaMap,
    ) -> Option<&'a SchemaNode> {
        if self.members > 1 {
            return None;
        }
        items
            .iter()
            .find(|item| read(item, schemas, &mut Reading::default()).is_some())
    }

    pub fn is_written_by(&self, member: &'a SchemaNode, schemas: &'a SchemaMap) -> bool {
        read(member, schemas, &mut Reading::default()).is_some_and(|own| {
            own.conflict.is_none()
                && own.shapes() == self.shapes()
                && (self.allows_null() || !own.allows_null())
        })
    }
}

pub fn has_typed_extras(member: &SchemaNode, schemas: &SchemaMap) -> bool {
    let target = match member {
        SchemaNode::Ref { name } => schemas.get(resolve_ref_name(name, schemas)),
        member => Some(member),
    };
    matches!(target, Some(SchemaNode::Object { additional_properties: Some(extra), .. })
        if !matches!(**extra, SchemaNode::Unknown { .. }))
}

pub fn is_reference_to_any_object(member: &SchemaNode, schemas: &SchemaMap) -> bool {
    let SchemaNode::Ref { name } = member else {
        return false;
    };
    matches!(schemas.get(resolve_ref_name(name, schemas)),
        Some(SchemaNode::Object { properties, additional_properties, .. })
            if properties.is_empty()
                && additional_properties
                    .as_deref()
                    .is_none_or(|extra| matches!(extra, SchemaNode::Unknown { .. })))
}

pub fn adds_to_an_object(member: &SchemaNode, schemas: &SchemaMap) -> bool {
    let is_union = match member {
        SchemaNode::Ref { name } => matches!(
            schemas.get(resolve_ref_name(name, schemas)),
            Some(SchemaNode::OneOf { .. } | SchemaNode::AnyOf { .. })
        ),
        member => matches!(member, SchemaNode::OneOf { .. } | SchemaNode::AnyOf { .. }),
    };
    !is_union || read(member, schemas, &mut Reading::default()).is_some()
}

pub fn items_of(items: &[&SchemaNode]) -> SchemaNode {
    match items {
        [] => SchemaNode::Unknown { description: None },
        [only] => (*only).clone(),
        several => SchemaNode::AllOf {
            items: several.iter().map(|item| (*item).clone()).collect(),
            nullable: false,
        },
    }
}

pub fn needs_empty_list(items: &[&SchemaNode], components: &[&str], cycles: &Cycles<'_>) -> bool {
    components.iter().any(|name| cycles.is_circular(name))
        || (items.len() > 1 && has_no_item(&items_of(items), cycles))
}

fn has_no_item(item: &SchemaNode, cycles: &Cycles<'_>) -> bool {
    conflict_in(item, cycles).is_some()
}

pub fn is_array(schema: &SchemaNode, schemas: &SchemaMap) -> bool {
    read(schema, schemas, &mut Reading::default()).is_some_and(|combined| {
        combined
            .shapes()
            .iter()
            .all(|shape| matches!(shape, Shape::Array { .. }))
    })
}

pub fn may_be_never(schema: &SchemaNode, schemas: &SchemaMap, mapping: TypeMapping) -> bool {
    match schema {
        SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => items.is_empty(),
        SchemaNode::AllOf { items, nullable } => Combined::of(items, *nullable, schemas)
            .is_some_and(|combined| {
                combined.conflict.is_some() || (mapping.revives() && !combined.has_objects())
            }),
        _ => false,
    }
}

fn conflict_in(schema: &SchemaNode, cycles: &Cycles<'_>) -> Option<String> {
    let SchemaNode::AllOf { items, nullable } = schema else {
        return None;
    };
    let combined = Combined::of(items, *nullable, cycles.schemas())?;
    if combined.conflict.is_some() {
        return combined.conflict;
    }
    combined.shapes().into_iter().find_map(|shape| match shape {
        Shape::Array {
            items,
            length,
            components,
        } if length.min.is_some_and(|min| min > 0)
            && items.len() > 1
            && !components.iter().any(|name| cycles.is_circular(name)) =>
        {
            conflict_in(&items_of(items), cycles)
        }
        _ => None,
    })
}

#[derive(Debug)]
struct Reading<'a> {
    open: Vec<&'a str>,
    known: HashMap<&'a str, Option<Combined<'a>>>,
    cut: usize,
    #[cfg(test)]
    steps: usize,
}

impl Default for Reading<'_> {
    fn default() -> Self {
        Self {
            open: Vec::new(),
            known: HashMap::new(),
            cut: usize::MAX,
            #[cfg(test)]
            steps: 0,
        }
    }
}

fn read<'a>(
    schema: &'a SchemaNode,
    schemas: &'a SchemaMap,
    reading: &mut Reading<'a>,
) -> Option<Combined<'a>> {
    let one = |shape: Shape<'a>, nullable: bool| {
        Some(Combined {
            all_objects: matches!(shape, Shape::Object(_) | Shape::Null),
            alternatives: vec![Alternative { shape, nullable }],
            conflict: None,
            members: 1,
            has_union: false,
        })
    };
    match schema {
        SchemaNode::Unknown { .. } => None,
        SchemaNode::Ref { name } => {
            if let Some(known) = reading.known.get(name.as_str()) {
                return Some(known.clone()?.reached_through(name, schema));
            }
            if let Some(depth) = reading.open.iter().position(|open| open == name) {
                reading.cut = reading.cut.min(depth);
                return None;
            }
            #[cfg(test)]
            {
                reading.steps += 1;
            }
            let depth = reading.open.len();
            let outer = std::mem::replace(&mut reading.cut, usize::MAX);
            reading.open.push(name);
            let target = schemas
                .get(name)
                .and_then(|target| read(target, schemas, reading));
            reading.open.pop();
            if reading.cut >= depth {
                reading.known.insert(name, target.clone());
                reading.cut = outer;
            } else {
                reading.cut = reading.cut.min(outer);
            }
            Some(target?.reached_through(name, schema))
        }
        SchemaNode::Primitive {
            primitive: PrimitiveKind::Null,
            ..
        } => one(Shape::Null, true),
        SchemaNode::Primitive {
            primitive,
            format,
            constraints,
            nullable,
            ..
        } => one(
            Shape::Primitive {
                primitive: *primitive,
                format: format.clone(),
                constraints: constraints.clone(),
            },
            *nullable,
        ),
        SchemaNode::Enum {
            values, nullable, ..
        } => {
            let written: Vec<_> = values
                .iter()
                .filter(|value| **value != EnumValue::Null)
                .cloned()
                .collect();
            let nullable = *nullable || written.len() < values.len();
            if written.is_empty() && nullable {
                one(Shape::Null, true)
            } else {
                one(Shape::Enum(written), nullable)
            }
        }
        SchemaNode::Array {
            items,
            length,
            nullable,
            ..
        } => {
            let items = match items.as_ref() {
                SchemaNode::Unknown { .. } => Vec::new(),
                item => vec![item],
            };
            one(
                Shape::Array {
                    items,
                    length: *length,
                    components: Vec::new(),
                },
                *nullable,
            )
        }
        SchemaNode::Object {
            properties,
            additional_properties,
            typeless: true,
            ..
        } if properties.is_empty()
            && additional_properties
                .as_deref()
                .is_none_or(|extra| matches!(extra, SchemaNode::Unknown { .. })) =>
        {
            None
        }
        SchemaNode::Object { nullable, .. } => one(Shape::Object(vec![schema]), *nullable),
        SchemaNode::AllOf { items, nullable } => combine(items, *nullable, schemas, reading),
        SchemaNode::OneOf {
            items, nullable, ..
        }
        | SchemaNode::AnyOf {
            items, nullable, ..
        } => {
            let mut alternatives = Vec::new();
            let mut conflict = None;
            for item in items {
                let member = read(item, schemas, reading)?;
                if member.conflict.is_some() {
                    conflict = conflict.or(Some(member));
                } else {
                    alternatives.extend(member.alternatives);
                }
            }
            for alternative in &mut alternatives {
                alternative.nullable |= *nullable;
            }
            alternatives.truncate(MOST_ALTERNATIVES);
            if alternatives.is_empty() {
                return conflict;
            }
            if alternatives
                .iter()
                .all(|alternative| matches!(alternative.shape, Shape::Object(_) | Shape::Null))
                && alternatives
                    .iter()
                    .any(|alternative| alternative.shape != Shape::Null)
            {
                let nullable = alternatives.iter().any(|alternative| alternative.nullable);
                return one(Shape::Object(vec![schema]), nullable);
            }
            Some(Combined {
                alternatives,
                conflict: None,
                members: 1,
                all_objects: false,
                has_union: true,
            })
        }
    }
}

fn combine<'a>(
    items: &'a [SchemaNode],
    nullable: bool,
    schemas: &'a SchemaMap,
    reading: &mut Reading<'a>,
) -> Option<Combined<'a>> {
    let mut members = items.iter().filter_map(|item| read(item, schemas, reading));
    let mut combined = members.next()?;
    for member in members {
        combined.members += 1;
        combined.all_objects &= member.all_objects;
        combined.has_union |= member.has_union;
        let mut fitting: Vec<Alternative<'a>> = Vec::new();
        let mut clash = None;
        for own in &combined.alternatives {
            for other in &member.alternatives {
                match own.both(other) {
                    Ok(both) if !fitting.contains(&both) => fitting.push(both),
                    Ok(_) => {}
                    Err(reason) => clash = clash.or(Some(reason)),
                }
            }
        }
        fitting.truncate(MOST_ALTERNATIVES);
        combined.conflict = combined.conflict.or(member.conflict);
        if fitting.is_empty() {
            combined.conflict = combined.conflict.or(clash);
        } else {
            combined.alternatives = fitting;
        }
    }
    if nullable {
        for alternative in &mut combined.alternatives {
            alternative.nullable = true;
        }
        if combined.conflict.take().is_some() {
            combined.alternatives = vec![Alternative {
                shape: Shape::Null,
                nullable: true,
            }];
        }
    }
    Some(combined)
}

impl<'a> Alternative<'a> {
    fn both(&self, other: &Self) -> Result<Self, String> {
        let nullable = self.nullable && other.nullable;
        match self.shape.both(&other.shape) {
            Some(shape) => Ok(Self { shape, nullable }),
            None if nullable => Ok(Self {
                shape: Shape::Null,
                nullable,
            }),
            None => Err(self.shape.clash(&other.shape)),
        }
    }
}

impl<'a> Shape<'a> {
    fn both(&self, other: &Self) -> Option<Self> {
        match (self, other) {
            (Self::Null, Self::Null) => Some(Self::Null),
            (
                Self::Primitive {
                    primitive,
                    format,
                    constraints,
                },
                Self::Primitive {
                    primitive: other_primitive,
                    format: other_format,
                    constraints: other_constraints,
                },
            ) => {
                let primitive = both_kinds(*primitive, *other_primitive)?;
                let format = both_formats(primitive, format.as_deref(), other_format.as_deref())?;
                let constraints = both_constraints(constraints, other_constraints)?;
                if matches!(primitive, PrimitiveKind::Integer | PrimitiveKind::Number)
                    && !has_number(primitive, &constraints.number)
                {
                    return None;
                }
                Some(Self::Primitive {
                    primitive,
                    format,
                    constraints,
                })
            }
            (Self::Enum(values), Self::Enum(others)) => {
                values_where(values, |value| others.contains(value))
            }
            (
                Self::Enum(values),
                Self::Primitive {
                    primitive,
                    constraints,
                    ..
                },
            )
            | (
                Self::Primitive {
                    primitive,
                    constraints,
                    ..
                },
                Self::Enum(values),
            ) => values_where(values, |value| allows(*primitive, constraints, value)),
            (
                Self::Array {
                    items,
                    length,
                    components,
                },
                Self::Array {
                    items: other_items,
                    length: other_length,
                    components: other_components,
                },
            ) => Some(Self::Array {
                items: distinct(items, other_items),
                length: both_lengths(*length, *other_length)?,
                components: distinct(components, other_components),
            }),
            (Self::Object(nodes), Self::Object(others)) => {
                Some(Self::Object(distinct(nodes, others)))
            }
            _ => None,
        }
    }

    fn clash(&self, other: &Self) -> String {
        if let (
            Self::Primitive { constraints, .. },
            Self::Primitive {
                constraints: others,
                ..
            },
        ) = (self, other)
            && let (Some(own), Some(other)) = (&constraints.pattern, &others.pattern)
            && own != other
        {
            return format!("the patterns `{own}` and `{other}`");
        }
        let (own, other) = (self.words(), other.words());
        if own == other {
            format!("{own} with limits that exclude each other")
        } else {
            format!("{own} and {other}")
        }
    }

    fn words(&self) -> String {
        match self {
            Self::Null => "null".into(),
            Self::Primitive {
                primitive, format, ..
            } => {
                let kind = match primitive {
                    PrimitiveKind::String => "a string",
                    PrimitiveKind::Number => "a number",
                    PrimitiveKind::Integer => "an integer",
                    PrimitiveKind::Boolean => "a boolean",
                    PrimitiveKind::Null => "null",
                };
                match format {
                    Some(format) => format!("{kind} of format `{format}`"),
                    None => kind.into(),
                }
            }
            Self::Enum(_) => "an enum".into(),
            Self::Array { .. } => "an array".into(),
            Self::Object(_) => "an object".into(),
        }
    }
}

fn distinct<T: Clone + PartialEq>(own: &[T], others: &[T]) -> Vec<T> {
    let mut all = own.to_vec();
    for other in others {
        if !all.contains(other) {
            all.push(other.clone());
        }
    }
    all
}

fn values_where<'a>(values: &[EnumValue], keep: impl Fn(&EnumValue) -> bool) -> Option<Shape<'a>> {
    let kept: Vec<_> = values.iter().filter(|value| keep(value)).cloned().collect();
    (!kept.is_empty()).then_some(Shape::Enum(kept))
}

fn allows(primitive: PrimitiveKind, constraints: &Constraints, value: &EnumValue) -> bool {
    match (primitive, value) {
        (PrimitiveKind::String, EnumValue::String(text)) => {
            let length = text.chars().count() as u32;
            constraints.length.min.is_none_or(|min| length >= min)
                && constraints.length.max.is_none_or(|max| length <= max)
        }
        (PrimitiveKind::Integer | PrimitiveKind::Number, EnumValue::Number(number)) => {
            let only = NumberBounds {
                minimum: Some(*number),
                maximum: Some(*number),
                ..NumberBounds::default()
            };
            (primitive == PrimitiveKind::Number || number.fract() == 0.0)
                && has_number(primitive, &both_bounds(&constraints.number, &only))
        }
        (PrimitiveKind::Boolean, EnumValue::Bool(_)) => true,
        _ => false,
    }
}

fn both_kinds(own: PrimitiveKind, other: PrimitiveKind) -> Option<PrimitiveKind> {
    match (own, other) {
        (PrimitiveKind::Integer, PrimitiveKind::Number)
        | (PrimitiveKind::Number, PrimitiveKind::Integer) => Some(PrimitiveKind::Integer),
        _ => (own == other).then_some(own),
    }
}

const STRING_FORMATS: [&[&str]; 17] = [
    &["uuidv4", "uuid"],
    &["date-time-utc", "date-time"],
    &["date"],
    &["time"],
    &["url", "uri", "uri-reference"],
    &["email"],
    &["hostname"],
    &["ipv4"],
    &["ipv6"],
    &["jwt"],
    &["ulid"],
    &["iban"],
    &["duration"],
    &["base64", "byte"],
    &["base64url"],
    &["int32", "uint64", "int64", "decimal", "float", "double"],
    &["binary"],
];

const NUMBER_FORMATS: [&str; 6] = ["int32", "uint64", "int64", "float", "double", "decimal"];

fn both_formats(
    primitive: PrimitiveKind,
    own: Option<&str>,
    other: Option<&str>,
) -> Option<Option<String>> {
    let (own, other) = match (own, other) {
        (Some(own), Some(other)) if own != other => (own, other),
        (own, other) => return Some(own.or(other).map(str::to_string)),
    };
    let narrower = |formats: &[&str]| {
        formats
            .iter()
            .find(|format| **format == own || **format == other)
            .map(|format| format.to_string())
    };
    if primitive != PrimitiveKind::String {
        return Some(narrower(&NUMBER_FORMATS).or(Some(own.to_string())));
    }
    let group = |format: &str| {
        STRING_FORMATS
            .iter()
            .position(|formats| formats.contains(&format))
    };
    match (group(own), group(other)) {
        (Some(group), Some(same)) if group == same => Some(narrower(STRING_FORMATS[group])),
        (Some(_), Some(_)) => None,
        (None, Some(_)) => Some(Some(other.to_string())),
        (_, None) => Some(Some(own.to_string())),
    }
}

fn both_constraints(own: &Constraints, other: &Constraints) -> Option<Constraints> {
    let pattern = match (&own.pattern, &other.pattern) {
        (Some(own), Some(other)) if own != other => return None,
        (own, other) => own.clone().or_else(|| other.clone()),
    };
    if let (Some(step), Some(other_step)) = (own.number.multiple_of, other.number.multiple_of) {
        common_multiple(step, other_step)?;
    }
    Some(Constraints {
        length: both_lengths(own.length, other.length)?,
        pattern,
        number: both_bounds(&own.number, &other.number),
    })
}

fn both_lengths(own: LengthBounds, other: LengthBounds) -> Option<LengthBounds> {
    let min = own.min.max(other.min);
    let max = own.max.into_iter().chain(other.max).min();
    let fits = max.is_none_or(|max| min.is_none_or(|min| min <= max));
    fits.then_some(LengthBounds { min, max })
}

fn both_bounds(own: &NumberBounds, other: &NumberBounds) -> NumberBounds {
    let highest = |a: Option<f64>, b: Option<f64>| a.into_iter().chain(b).reduce(f64::max);
    let lowest = |a: Option<f64>, b: Option<f64>| a.into_iter().chain(b).reduce(f64::min);
    tightest_bounds(&NumberBounds {
        minimum: highest(own.minimum, other.minimum),
        maximum: lowest(own.maximum, other.maximum),
        exclusive_minimum: highest(own.exclusive_minimum, other.exclusive_minimum),
        exclusive_maximum: lowest(own.exclusive_maximum, other.exclusive_maximum),
        multiple_of: match (own.multiple_of, other.multiple_of) {
            (Some(own), Some(other)) => common_multiple(own, other),
            (own, other) => own.or(other),
        },
    })
}

pub fn conflict_warnings(spec: &ParsedSpec) -> Vec<String> {
    let cycles = Cycles::new(&spec.schemas);
    let mut found = Vec::new();
    for (name, schema) in &spec.schemas {
        collect(
            schema,
            format!("components.schemas.{name}"),
            false,
            &cycles,
            &mut found,
        );
    }
    for operation in &spec.operations {
        let id = &operation.operation_id;
        if let Some(body) = &operation.request_body {
            collect(
                body,
                format!("the request body of {id}"),
                false,
                &cycles,
                &mut found,
            );
        }
        for (code, schema) in &operation.responses {
            collect(
                schema,
                format!("the {code} response of {id}"),
                false,
                &cycles,
                &mut found,
            );
        }
    }
    found
}

fn collect(
    schema: &SchemaNode,
    location: String,
    is_settled: bool,
    cycles: &Cycles<'_>,
    found: &mut Vec<String>,
) {
    match schema {
        SchemaNode::Object { properties, .. } => {
            for (name, property) in properties {
                collect(
                    property,
                    format!("{location}.properties.{name}"),
                    false,
                    cycles,
                    found,
                );
            }
        }
        SchemaNode::Array { items, .. } => {
            collect(items, format!("{location}.items"), false, cycles, found);
        }
        SchemaNode::AllOf { items, nullable } => {
            if !is_settled && let Some(reason) = conflict_in(schema, cycles) {
                found.push(format!(
                    "{location} has allOf members that no generated value fits together ({reason}), so its factory values fit only some of them"
                ));
                return;
            }
            let is_settled = is_settled
                || Combined::of(items, *nullable, cycles.schemas())
                    .is_some_and(|combined| combined.replaces_members());
            for (index, item) in items.iter().enumerate() {
                collect(
                    item,
                    format!("{location}.allOf[{index}]"),
                    is_settled,
                    cycles,
                    found,
                );
            }
        }
        SchemaNode::OneOf { items, .. } => {
            for (index, item) in items.iter().enumerate() {
                collect(
                    item,
                    format!("{location}.oneOf[{index}]"),
                    is_settled,
                    cycles,
                    found,
                );
            }
        }
        SchemaNode::AnyOf { items, .. } => {
            for (index, item) in items.iter().enumerate() {
                collect(
                    item,
                    format!("{location}.anyOf[{index}]"),
                    is_settled,
                    cycles,
                    found,
                );
            }
        }
        SchemaNode::Ref { .. }
        | SchemaNode::Primitive { .. }
        | SchemaNode::Enum { .. }
        | SchemaNode::Unknown { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conflict(own: (PrimitiveKind, Constraints), other: (PrimitiveKind, Constraints)) -> String {
        let items = [own, other].map(|(primitive, constraints)| SchemaNode::Primitive {
            primitive,
            format: None,
            constraints,
            nullable: false,
            description: None,
        });
        Combined::of(&items, false, &SchemaMap::new())
            .unwrap()
            .conflict
            .unwrap_or_default()
    }

    fn at_least(minimum: f64) -> Constraints {
        Constraints {
            number: NumberBounds {
                minimum: Some(minimum),
                ..NumberBounds::default()
            },
            ..Constraints::default()
        }
    }

    fn at_most(maximum: f64) -> Constraints {
        Constraints {
            number: NumberBounds {
                maximum: Some(maximum),
                ..NumberBounds::default()
            },
            ..Constraints::default()
        }
    }

    fn matching(pattern: &str) -> Constraints {
        Constraints {
            pattern: Some(pattern.into()),
            ..Constraints::default()
        }
    }

    #[test]
    fn limits_that_exclude_each_other_are_a_conflict() {
        use PrimitiveKind::{Integer, Number, String as Text};
        assert_eq!(
            conflict((Integer, at_least(9.0)), (Integer, at_most(3.0))),
            "an integer with limits that exclude each other"
        );
        assert_ne!(
            conflict((Integer, at_least(1.2)), (Number, at_most(1.8))),
            ""
        );
        assert_eq!(
            conflict((Number, at_least(1.2)), (Number, at_most(1.8))),
            ""
        );
        assert_eq!(
            conflict((Text, matching("^a")), (Text, matching("b$"))),
            "the patterns `^a` and `b$`"
        );
        assert_eq!(conflict((Text, matching("^a")), (Text, matching("^a"))), "");
    }

    #[test]
    fn unions_reached_by_two_paths_are_read_once() {
        let steps = |depth: usize| {
            let union = |below: usize| SchemaNode::OneOf {
                items: ["A", "B"]
                    .map(|side| SchemaNode::Ref {
                        name: format!("{side}{below}"),
                    })
                    .to_vec(),
                nullable: false,
                discriminator: None,
            };
            let text = SchemaNode::Enum {
                values: vec![EnumValue::String("a".into())],
                nullable: false,
                is_const: false,
                description: None,
            };
            let mut schemas = SchemaMap::new();
            for side in ["A", "B"] {
                schemas.insert(format!("{side}0"), text.clone());
                for at in 1..=depth {
                    schemas.insert(format!("{side}{at}"), union(at - 1));
                }
            }
            let mut reading = Reading::default();
            let top = union(depth);
            assert!(read(&top, &schemas, &mut reading).is_some());
            reading.steps
        };
        assert_eq!((steps(20), steps(40)), (42, 82));
    }
}
