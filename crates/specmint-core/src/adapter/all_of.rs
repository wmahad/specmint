use std::collections::{BTreeSet, HashMap, HashSet};
use std::ptr;
use std::rc::Rc;

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use super::model::common_multiple;
use super::object_limits::{Declared, Limited};
use super::scope::Scope;
use super::validate::{SpecNote, index, key, resolve_pointer};

const SHAPE_KEYS: [&str; 17] = [
    "properties",
    "additionalProperties",
    "patternProperties",
    "propertyNames",
    "unevaluatedProperties",
    "dependentSchemas",
    "required",
    "discriminator",
    "items",
    "prefixItems",
    "contains",
    "oneOf",
    "anyOf",
    "not",
    "if",
    "then",
    "else",
];

const OBJECT_KEYS: [&str; 5] = [
    "properties",
    "additionalProperties",
    "patternProperties",
    "required",
    "discriminator",
];

const OBJECT_FIELDS: [&str; 3] = ["properties", "required", "additionalProperties"];

const LIMIT_KEYS: [&str; 11] = [
    "format",
    "minimum",
    "exclusiveMinimum",
    "maximum",
    "exclusiveMaximum",
    "multipleOf",
    "minLength",
    "maxLength",
    "minItems",
    "maxItems",
    "pattern",
];

pub(super) const ANNOTATIONS: [&str; 12] = [
    "title",
    "description",
    "default",
    "example",
    "examples",
    "deprecated",
    "externalDocs",
    "summary",
    "$comment",
    "readOnly",
    "writeOnly",
    "xml",
];

pub(super) const TYPE_LIST_MARK: &str = "x-type-list";

pub(super) const MOST_COPIED: usize = 10_000;
const MOST_EXACT_STEPS: f64 = 1e14;
pub(super) const MOST_SPLIT: usize = 1_000;
pub(super) const DEEPEST_COPY: usize = 128;

pub(super) struct Folded {
    pub doc: Value,
    pub notes: Vec<SpecNote>,
}

pub(super) fn fold_all_of_constraints(doc: &Value) -> Option<Folded> {
    let mut placing = Fold::of(doc);
    let placed = placing.place_object_limits(doc, "", Scope::Document);
    let mut fold = Fold::of(&placed);
    let folded = fold.rewrite(&placed, "", Scope::Document, Position::Elsewhere);
    let mut notes = placing.notes;
    notes.extend(fold.notes);
    (placing.changed || fold.changed || !notes.is_empty()).then_some(Folded { doc: folded, notes })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    String,
    Number,
    Integer,
    Boolean,
    Array,
}

impl Kind {
    fn of(schema: &Map<String, Value>) -> Option<Self> {
        Some(match schema.get("type")?.as_str()? {
            "string" => Self::String,
            "number" => Self::Number,
            "integer" => Self::Integer,
            "boolean" => Self::Boolean,
            "array" => Self::Array,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Number => "number",
            Self::Integer => "integer",
            Self::Boolean => "boolean",
            Self::Array => "array",
        }
    }

    fn both(self, other: Self) -> Option<Self> {
        match (self, other) {
            (Self::Number, Self::Integer) | (Self::Integer, Self::Number) => Some(Self::Integer),
            _ => (self == other).then_some(self),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape {
    Objects,
    Values,
    Mixed,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Bound {
    value: f64,
    exclusive: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Limits {
    format: Option<String>,
    minimum: Option<Bound>,
    maximum: Option<Bound>,
    multiple_of: Option<f64>,
    length: (Option<u64>, Option<u64>),
    items: (Option<u64>, Option<u64>),
    patterns: BTreeSet<String>,
}

impl Limits {
    fn of(schema: &Map<String, Value>) -> Self {
        let bound = |limit: &str, exclusive: &str| {
            Some(Bound {
                value: schema.get(limit)?.as_f64()?,
                exclusive: schema.get(exclusive) == Some(&Value::Bool(true)),
            })
        };
        let count = |name: &str| schema.get(name).and_then(Value::as_u64);
        let text = |name: &str| schema.get(name).and_then(Value::as_str).map(str::to_string);
        Self {
            format: text("format"),
            minimum: bound("minimum", "exclusiveMinimum"),
            maximum: bound("maximum", "exclusiveMaximum"),
            multiple_of: schema
                .get("multipleOf")
                .and_then(Value::as_f64)
                .filter(|step| *step > 0.0),
            length: (count("minLength"), count("maxLength")),
            items: (count("minItems"), count("maxItems")),
            patterns: text("pattern").into_iter().collect(),
        }
    }

    fn names(&self) -> Vec<&'static str> {
        [
            ("format", self.format.is_some()),
            ("minimum", self.minimum.is_some()),
            ("maximum", self.maximum.is_some()),
            ("multipleOf", self.multiple_of.is_some()),
            ("minLength", self.length.0.is_some()),
            ("maxLength", self.length.1.is_some()),
            ("minItems", self.items.0.is_some()),
            ("maxItems", self.items.1.is_some()),
            ("pattern", !self.patterns.is_empty()),
        ]
        .into_iter()
        .filter_map(|(name, set)| set.then_some(name))
        .collect()
    }

    fn keep(&mut self, names: &[&str]) {
        let all = std::mem::take(self);
        let kept = |name: &str| names.contains(&name);
        *self = Self {
            format: all.format.filter(|_| kept("format")),
            minimum: all.minimum.filter(|_| kept("minimum")),
            maximum: all.maximum.filter(|_| kept("maximum")),
            multiple_of: all.multiple_of.filter(|_| kept("multipleOf")),
            length: (
                all.length.0.filter(|_| kept("minLength")),
                all.length.1.filter(|_| kept("maxLength")),
            ),
            items: (
                all.items.0.filter(|_| kept("minItems")),
                all.items.1.filter(|_| kept("maxItems")),
            ),
            patterns: all
                .patterns
                .into_iter()
                .filter(|_| kept("pattern"))
                .collect(),
        };
    }

    fn for_kind(self, kind: Kind) -> Self {
        let none = Self::default();
        match kind {
            Kind::String => Self {
                format: self.format,
                length: self.length,
                patterns: self.patterns,
                ..none
            },
            Kind::Number => Self {
                format: self.format,
                minimum: self.minimum,
                maximum: self.maximum,
                multiple_of: self.multiple_of,
                ..none
            },
            Kind::Integer => Self {
                format: self.format,
                minimum: self
                    .minimum
                    .map(|bound| whole(bound, f64::ceil))
                    .filter(|bound| bound.value as i64 != i64::MIN),
                maximum: self
                    .maximum
                    .map(|bound| whole(bound, f64::floor))
                    .filter(|bound| bound.value as i64 != i64::MAX),
                multiple_of: self
                    .multiple_of
                    .and_then(integer_step)
                    .map(|step| step as f64),
                ..none
            },
            Kind::Array => Self {
                items: self.items,
                ..none
            },
            Kind::Boolean => none,
        }
    }

    fn tighten(&mut self, other: Self) -> Self {
        self.minimum = tighter(self.minimum, other.minimum, |a, b| a > b);
        self.maximum = tighter(self.maximum, other.maximum, |a, b| a < b);
        self.length = tighter_counts(self.length, other.length);
        self.items = tighter_counts(self.items, other.items);
        let mut refused = Self::default();
        match (&self.format, other.format) {
            (Some(own), Some(format)) if *own != format => refused.format = Some(format),
            (None, format) => self.format = format,
            _ => {}
        }
        match (self.multiple_of, other.multiple_of) {
            (Some(own), Some(step)) => match common_multiple(own, step) {
                Some(both) => self.multiple_of = Some(both),
                None => refused.multiple_of = Some(step),
            },
            (own, step) => self.multiple_of = own.or(step),
        }
        let both: BTreeSet<String> = self.patterns.union(&other.patterns).cloned().collect();
        if both.len() < 2 || !both.iter().any(|pattern| is_numbered(pattern)) {
            self.patterns = both;
        } else {
            refused.patterns = other.patterns.difference(&self.patterns).cloned().collect();
        }
        refused
    }

    fn accepts(&self, value: &Value) -> bool {
        match value {
            Value::String(text) => {
                let length = text.chars().count() as u64;
                self.length.0.is_none_or(|min| length >= min)
                    && self.length.1.is_none_or(|max| length <= max)
            }
            Value::Number(number) => {
                let number = number.as_f64().unwrap_or_default();
                let above = |bound: Bound| {
                    number > bound.value || (!bound.exclusive && number == bound.value)
                };
                let below = |bound: Bound| {
                    number < bound.value || (!bound.exclusive && number == bound.value)
                };
                self.minimum.is_none_or(above)
                    && self.maximum.is_none_or(below)
                    && self
                        .multiple_of
                        .is_none_or(|step| is_multiple(number, step))
            }
            _ => true,
        }
    }

    fn clash(&self, kind: Kind) -> Option<&'static [&'static str]> {
        let limits = self.clone().for_kind(kind);
        let crossed = |(min, max): (Option<u64>, Option<u64>)| matches!((min, max), (Some(a), Some(b)) if a > b);
        if crossed(limits.length) {
            return Some(&["minLength", "maxLength"]);
        }
        if crossed(limits.items) {
            return Some(&["minItems", "maxItems"]);
        }
        let (min, max) = (limits.minimum?, limits.maximum?);
        let inside = |value: f64| {
            (value > min.value || (!min.exclusive && value == min.value))
                && (value < max.value || (!max.exclusive && value == max.value))
        };
        let between = min.value < max.value || inside(min.value);
        let step = match kind {
            Kind::Integer => Some(limits.multiple_of.unwrap_or(1.0)),
            _ => limits.multiple_of,
        };
        let reached = step.is_none_or(|step| {
            let steps = min.value / step;
            if steps.abs() > MOST_EXACT_STEPS {
                return true;
            }
            let nearest = steps.round();
            let first = if is_multiple(min.value, step) {
                nearest
            } else {
                steps.ceil()
            };
            [first, first + 1.0].into_iter().any(|steps| {
                let value = steps * step;
                let near = |bound: f64| (value - bound).abs() <= f64::EPSILON * 4.0 * bound.abs();
                if near(min.value) {
                    inside(min.value)
                } else if near(max.value) {
                    inside(max.value)
                } else {
                    inside(value)
                }
            })
        });
        match (between && reached, between && limits.multiple_of.is_some()) {
            (true, _) => None,
            (false, true) => Some(&["minimum", "maximum", "multipleOf"]),
            (false, false) => Some(&["minimum", "maximum"]),
        }
    }

    fn pattern(&self) -> Option<String> {
        if self.patterns.len() < 2 {
            return self.patterns.first().cloned();
        }
        let each: String = self
            .patterns
            .iter()
            .map(|pattern| format!("(?=[\\s\\S]*(?:{pattern}))"))
            .collect();
        Some(format!("^{each}"))
    }

    fn write(&self, schema: &mut Map<String, Value>, kind: Kind) {
        if let Some(format) = &self.format {
            schema.insert("format".into(), json!(format));
        }
        let number = |value: f64| match kind {
            Kind::Integer => json!(value as i64),
            _ if value.fract() == 0.0 && value.abs() < i64::MAX as f64 => json!(value as i64),
            _ => json!(value),
        };
        for (limit, exclusive, bound) in [
            ("minimum", "exclusiveMinimum", self.minimum),
            ("maximum", "exclusiveMaximum", self.maximum),
        ] {
            if let Some(bound) = bound {
                schema.insert(limit.into(), number(bound.value));
                if bound.exclusive {
                    schema.insert(exclusive.into(), Value::Bool(true));
                }
            }
        }
        if let Some(step) = self.multiple_of {
            schema.insert("multipleOf".into(), number(step));
        }
        for (name, count) in [
            ("minLength", self.length.0),
            ("maxLength", self.length.1),
            ("minItems", self.items.0),
            ("maxItems", self.items.1),
        ] {
            if let Some(count) = count {
                schema.insert(name.into(), json!(count));
            }
        }
        if let Some(pattern) = self.pattern() {
            schema.insert("pattern".into(), json!(pattern));
        }
    }
}

fn is_multiple(number: f64, step: f64) -> bool {
    let steps = number / step;
    (steps - steps.round()).abs() <= f64::EPSILON * 4.0 * steps.abs()
}

pub(super) fn only_constrains(schema: &Value) -> bool {
    schema.as_object().is_some_and(|map| {
        map.keys().all(|name| {
            LIMIT_KEYS.contains(&name.as_str())
                || ANNOTATIONS.contains(&name.as_str())
                || name.starts_with("x-")
        })
    })
}

pub(super) fn write_whole_limits(schema: &mut Map<String, Value>) {
    const NUMBERS: [&str; 3] = ["minimum", "maximum", "multipleOf"];
    let fractional = NUMBERS
        .iter()
        .filter_map(|name| schema.get(*name))
        .any(|limit| limit.is_number() && !limit.is_i64());
    if !fractional || Kind::of(schema) != Some(Kind::Integer) {
        return;
    }
    let whole = Limits::of(schema).for_kind(Kind::Integer);
    for name in NUMBERS
        .iter()
        .chain(&["exclusiveMinimum", "exclusiveMaximum"])
    {
        schema.shift_remove(*name);
    }
    Limits {
        format: None,
        ..whole
    }
    .write(schema, Kind::Integer);
}

fn integer_step(step: f64) -> Option<i64> {
    (1..=10_000_u32)
        .map(|times| step * f64::from(times))
        .find(|whole| {
            whole.round() >= 1.0 && (whole - whole.round()).abs() <= f64::EPSILON * 4.0 * whole
        })
        .map(|whole| whole.round())
        .or_else(|| decimal_integer_step(step))
        .filter(|whole| *whole != 1.0 && *whole < i64::MAX as f64)
        .map(|whole| whole as i64)
}

fn decimal_integer_step(step: f64) -> Option<f64> {
    let text = step.to_string();
    let (whole, fraction) = text.split_once('.')?;
    let scale = 10_u64.checked_pow(u32::try_from(fraction.len()).ok()?)?;
    let digits: u64 = format!("{whole}{fraction}").parse().ok()?;
    Some((digits / greatest_divisor(digits, scale)) as f64)
}

fn greatest_divisor(a: u64, b: u64) -> u64 {
    let (mut divisor, mut rest) = (a, b);
    while rest != 0 {
        (divisor, rest) = (rest, divisor % rest);
    }
    divisor
}

fn whole(bound: Bound, round: fn(f64) -> f64) -> Bound {
    if bound.value.fract() == 0.0 {
        return bound;
    }
    Bound {
        value: round(bound.value),
        exclusive: false,
    }
}

fn tighter(a: Option<Bound>, b: Option<Bound>, wins: fn(f64, f64) -> bool) -> Option<Bound> {
    let (Some(a), Some(b)) = (a, b) else {
        return a.or(b);
    };
    Some(if a.value == b.value {
        Bound {
            value: a.value,
            exclusive: a.exclusive || b.exclusive,
        }
    } else if wins(a.value, b.value) {
        a
    } else {
        b
    })
}

fn tighter_counts(
    a: (Option<u64>, Option<u64>),
    b: (Option<u64>, Option<u64>),
) -> (Option<u64>, Option<u64>) {
    let least = |a: Option<u64>, b: Option<u64>| match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        _ => a.or(b),
    };
    (a.0.max(b.0), least(a.1, b.1))
}

fn is_numbered(pattern: &str) -> bool {
    pattern
        .as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'\\' && (pair[1].is_ascii_digit() || pair[1] == b'k'))
        || pattern.contains("(?<")
}

#[derive(Debug, Clone)]
struct Typed<'a> {
    kind: Kind,
    nullable: bool,
    items: Option<&'a Value>,
    limits: Limits,
    exact: bool,
}

impl<'a> Typed<'a> {
    fn of(schema: &'a Map<String, Value>) -> Option<Self> {
        let kind = Kind::of(schema)?;
        let written = Limits::of(schema);
        let limits = written.clone().for_kind(kind);
        Some(Self {
            kind,
            nullable: is_nullable(schema),
            items: schema.get("items"),
            exact: written.minimum == limits.minimum && written.maximum == limits.maximum
                || kind != Kind::Integer,
            limits,
        })
    }

    fn both(&self, other: &Self) -> Option<Self> {
        let kind = self.kind.both(other.kind)?;
        let mut limits = self.limits.clone();
        if limits.tighten(other.limits.clone()) != Limits::default() {
            return None;
        }
        Some(Self {
            kind,
            nullable: self.nullable && other.nullable,
            items: match (self.items, other.items) {
                (Some(own), Some(items)) if !same(own, items) => return None,
                (own, items) => own.or(items),
            },
            limits: limits.for_kind(kind),
            exact: true,
        })
    }

    fn is_written_as(&self, other: &Self) -> bool {
        other.exact
            && self.kind == other.kind
            && self.nullable == other.nullable
            && self.limits == other.limits
            && match (self.items, other.items) {
                (Some(own), Some(items)) => same(own, items),
                (own, items) => own.is_none() && items.is_none(),
            }
    }

    fn accepts(&self, value: &Value) -> bool {
        let fits = match self.kind {
            Kind::String => value.is_string(),
            Kind::Number => value.is_number(),
            Kind::Integer => value.as_f64().is_some_and(|number| number.fract() == 0.0),
            Kind::Boolean => value.is_boolean(),
            Kind::Array => value.is_array(),
        };
        value.is_null() || (fits && self.limits.accepts(value))
    }

    fn write(&self) -> Map<String, Value> {
        let mut schema = Map::new();
        schema.insert("type".into(), json!(self.kind.name()));
        if self.nullable {
            schema.insert("nullable".into(), Value::Bool(true));
        }
        self.limits.write(&mut schema, self.kind);
        schema
    }
}

fn same(a: &Value, b: &Value) -> bool {
    ptr::eq(a, b) || a == b
}

pub(super) fn is_nullable(schema: &Map<String, Value>) -> bool {
    schema.get("nullable") == Some(&Value::Bool(true))
}

#[derive(Debug, Clone)]
struct Values<'a> {
    schema: &'a Map<String, Value>,
    values: Vec<&'a Value>,
    nullable: bool,
}

impl<'a> Values<'a> {
    fn of(schema: &'a Map<String, Value>, listed: &'a [Value]) -> Self {
        Self {
            schema,
            values: listed.iter().filter(|value| !value.is_null()).collect(),
            nullable: is_nullable(schema) || listed.contains(&Value::Null),
        }
    }

    fn lists(&self, value: &Value) -> bool {
        self.values.iter().any(|own| {
            *own == value || matches!((own.as_f64(), value.as_f64()), (Some(a), Some(b)) if a == b)
        })
    }

    fn write(&self) -> Value {
        let mut schema = self.schema.clone();
        let mut listed: Vec<Value> = self.values.iter().map(|value| (*value).clone()).collect();
        schema.shift_remove("nullable");
        if self.nullable {
            schema.insert("nullable".into(), Value::Bool(true));
            listed.push(Value::Null);
        }
        schema.insert("enum".into(), Value::Array(listed));
        Value::Object(schema)
    }
}

#[derive(Debug, Clone)]
enum Member<'a> {
    Untyped(Limits),
    Typed(Typed<'a>),
    Values(Values<'a>),
    Unlimited,
    Other,
}

type Names = Vec<(usize, Vec<&'static str>)>;

enum Kept<'a> {
    Written(usize),
    Typed(Typed<'a>, Option<ListRef<'a>>),
    Values(Values<'a>),
}

#[derive(Clone)]
struct ListRef<'a> {
    member: usize,
    items: &'a Value,
    unwritten: Names,
}

struct Plan<'a> {
    class: Member<'a>,
    kept: Vec<Kept<'a>>,
    unwritten: Names,
    untyped: Names,
    absorbs_beside: bool,
}

impl<'a> Plan<'a> {
    fn list_refs(&self) -> impl Iterator<Item = &ListRef<'a>> {
        self.kept.iter().filter_map(|kept| match kept {
            Kept::Typed(_, list) => list.as_ref(),
            _ => None,
        })
    }

    fn keeps_all(&self, written: usize) -> bool {
        self.kept.len() == written
            && self
                .kept
                .iter()
                .all(|kept| matches!(kept, Kept::Written(_)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Position {
    Schema,
    Member { constrained: bool },
    Elsewhere,
}

pub(super) struct Fold<'a> {
    source: &'a Value,
    pub(super) notes: Vec<SpecNote>,
    pub(super) changed: bool,
    pub(super) limited: HashMap<*const Map<String, Value>, Limited>,
    pub(super) placed: HashMap<*const Map<String, Value>, (Value, bool)>,
    pub(super) copying: Vec<*const Value>,
    pub(super) cut: bool,
    pub(super) declared: HashMap<(*const Map<String, Value>, &'a str), Declared<'a>>,
    pub(super) open: HashMap<*const Map<String, Value>, Rc<Vec<&'a str>>>,
    pub(super) components: HashSet<*const Map<String, Value>>,
    plans: HashMap<*const Map<String, Value>, Option<Rc<Plan<'a>>>>,
    lists: HashMap<*const Value, Rc<Vec<&'a Map<String, Value>>>>,
    sizes: HashMap<*const Map<String, Value>, usize>,
    kept_refs: HashMap<*const Map<String, Value>, bool>,
    copies: HashMap<*const Value, Value>,
    null_accepted: HashMap<*const Map<String, Value>, bool>,
    null_open: HashMap<*const Map<String, Value>, usize>,
    null_waiting: IndexMap<*const Map<String, Value>, usize>,
    null_depends_on: usize,
    shapes: HashMap<*const Map<String, Value>, Shape>,
    #[cfg(test)]
    pub(super) steps: usize,
}

impl<'a> Fold<'a> {
    pub(super) fn of(source: &'a Value) -> Self {
        Self {
            source,
            notes: Vec::new(),
            changed: false,
            limited: HashMap::new(),
            placed: HashMap::new(),
            copying: Vec::new(),
            cut: false,
            declared: HashMap::new(),
            open: HashMap::new(),
            components: source
                .pointer("/components/schemas")
                .and_then(Value::as_object)
                .into_iter()
                .flat_map(|schemas| schemas.values())
                .filter_map(Value::as_object)
                .map(ptr::from_ref)
                .collect(),
            plans: HashMap::new(),
            lists: HashMap::new(),
            sizes: HashMap::new(),
            kept_refs: HashMap::new(),
            copies: HashMap::new(),
            null_accepted: HashMap::new(),
            null_open: HashMap::new(),
            null_waiting: IndexMap::new(),
            null_depends_on: usize::MAX,
            shapes: HashMap::new(),
            #[cfg(test)]
            steps: 0,
        }
    }

    pub(super) fn step(&mut self) {
        #[cfg(test)]
        {
            self.steps += 1;
            assert!(
                self.steps < 1_000_000,
                "folding does not stay in proportion"
            );
        }
    }

    fn rewrite(
        &mut self,
        value: &'a Value,
        at: &str,
        scope: Scope<'_>,
        position: Position,
    ) -> Value {
        if !scope.reaches_schemas() {
            return value.clone();
        }
        self.step();
        match value {
            Value::Object(map) => {
                let plan = scope.is_node().then(|| self.plan(map)).flatten();
                let written = map.iter().map(|(name, child)| {
                    let child_position = match &plan {
                        Some(plan) if name == "allOf" => Position::Member {
                            constrained: !matches!(plan.class, Member::Untyped(_))
                                || position == Position::Member { constrained: true },
                        },
                        _ if name == "anyOf" && map.contains_key(TYPE_LIST_MARK) => {
                            Position::Elsewhere
                        }
                        _ if scope.holds_schema_at(name) => Position::Schema,
                        _ => Position::Elsewhere,
                    };
                    let child_scope = scope.field(name, child);
                    let child = self.rewrite(child, &key(at, name), child_scope, child_position);
                    (name.clone(), child)
                });
                let mut written: Map<String, Value> = written.collect();
                if scope.is_node() && position != Position::Elsewhere {
                    self.note_clash(map, plan.as_deref(), at);
                    self.note_beside_union(map, at);
                }
                if scope.is_node() {
                    self.place_properties_beside_union(map, &mut written);
                }
                match plan {
                    Some(plan) => self.fold(map, &plan, &mut written, at, position),
                    None if position == Position::Schema => self.note_untyped(map, at),
                    None => {}
                }
                Value::Object(written)
            }
            Value::Array(items) => items
                .iter()
                .enumerate()
                .map(|(i, child)| self.rewrite(child, &index(at, i), scope.entry(), position))
                .collect(),
            _ => value.clone(),
        }
    }

    fn note_clash(&mut self, map: &'a Map<String, Value>, plan: Option<&Plan<'a>>, at: &str) {
        if map.contains_key("enum") {
            return;
        }
        let clash = |typed: &Typed| Some((typed.limits.clash(typed.kind)?, typed.nullable));
        let found = match plan {
            Some(plan) => {
                let members = map.get("allOf").and_then(Value::as_array);
                let told = members.into_iter().flatten().any(|schema| {
                    matches!(self.member(schema), Member::Typed(typed) if clash(&typed).is_some())
                });
                plan.kept.iter().find_map(|kept| match kept {
                    Kept::Typed(typed, _) if !told => clash(typed),
                    _ => None,
                })
            }
            None => Typed::of(map).as_ref().and_then(clash),
        };
        if let Some((names, nullable)) = found {
            let names: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
            let satisfies = if nullable || is_nullable(map) {
                "only `null` satisfies"
            } else {
                "no value satisfies"
            };
            self.notes.push(SpecNote::new(
                format!("{satisfies} {} together", listed(&names)),
                at.to_string(),
            ));
        }
    }

    fn note_beside_union(&mut self, map: &'a Map<String, Value>, at: &str) {
        if map.contains_key("enum") || map.contains_key("allOf") {
            return;
        }
        let Some((union, members)) = union_of(map) else {
            return;
        };
        let rules_null_out = map.get("type").filter(|_| !is_nullable(map));
        if let Some(kind) = rules_null_out.and_then(Value::as_str)
            && !map.contains_key("properties")
            && members.iter().any(|schema| self.accepts_null(schema))
        {
            self.notes.push(SpecNote::new(
                format!(
                    "`type: {kind}` rules out the `null` a `{union}` member allows, but the generated code accepts it"
                ),
                at.to_string(),
            ));
        }
        let limits = Limits::of(map);
        if limits == Limits::default() {
            return;
        }
        let names: BTreeSet<&str> = if map.contains_key("type") {
            Kind::of(map)
                .map(|kind| limits.for_kind(kind).names())
                .into_iter()
                .flatten()
                .collect()
        } else {
            let mut names = BTreeSet::new();
            for schema in members {
                self.applying(&limits, schema, &mut HashSet::new(), &mut names);
            }
            names
        };
        self.notes.extend(names.into_iter().map(|name| {
            SpecNote::new(
                format!("`{name}` is beside `{union}`, so the generated code does not check it"),
                at.to_string(),
            )
        }));
    }

    fn place_properties_beside_union(
        &mut self,
        map: &'a Map<String, Value>,
        written: &mut Map<String, Value>,
    ) {
        let decided = ["type", "enum", "allOf"]
            .iter()
            .any(|name| map.contains_key(*name));
        let has_properties = map
            .get("properties")
            .and_then(Value::as_object)
            .is_some_and(|properties| !properties.is_empty());
        if decided || !has_properties {
            return;
        }
        let Some((union, members)) = union_of(map) else {
            return;
        };
        let accepts_null = members.iter().any(|schema| self.accepts_null(schema));
        let split = match self.union_shape(members, &mut Vec::new()) {
            Shape::Values => Some(None),
            Shape::Mixed => {
                let mut shared = Map::from_iter([("type".to_string(), json!("object"))]);
                for name in OBJECT_FIELDS {
                    if let Some(value) = written.get(name) {
                        shared.insert(name.into(), value.clone());
                    }
                }
                let shared = Value::Object(shared);
                let mut left = MOST_SPLIT;
                members
                    .iter()
                    .map(|schema| self.with_properties(schema, &shared, &mut left))
                    .collect::<Option<Vec<Value>>>()
                    .map(Some)
            }
            Shape::Objects | Shape::Unknown => None,
        };
        if let Some(split) = split {
            for name in OBJECT_FIELDS.iter().chain(&["discriminator"]) {
                written.shift_remove(*name);
            }
            if let Some(split) = split {
                written.insert(union.into(), Value::Array(split));
            }
            self.changed = true;
        } else if accepts_null && !is_nullable(map) {
            written.insert("nullable".into(), Value::Bool(true));
            self.changed = true;
        }
    }

    fn with_properties(
        &mut self,
        schema: &'a Value,
        shared: &Value,
        left: &mut usize,
    ) -> Option<Value> {
        *left = left.checked_sub(1)?;
        let nullable = self.accepts_null(schema);
        let mut placed = match self.shape(schema, &mut Vec::new()) {
            Shape::Values => return Some(self.copy(schema)),
            Shape::Objects => {
                Map::from_iter([("allOf".to_string(), json!([self.copy(schema), shared]))])
            }
            Shape::Mixed => {
                let (union, members) = self.union_under(schema)?;
                let members = members
                    .iter()
                    .map(|schema| self.with_properties(schema, shared, left))
                    .collect::<Option<Vec<Value>>>()?;
                Map::from_iter([(union.to_string(), Value::Array(members))])
            }
            Shape::Unknown => return None,
        };
        if nullable {
            placed.insert("nullable".into(), Value::Bool(true));
        }
        Some(Value::Object(placed))
    }

    fn union_shape(
        &mut self,
        members: &'a [Value],
        seen: &mut Vec<*const Map<String, Value>>,
    ) -> Shape {
        members
            .iter()
            .map(|schema| self.shape(schema, seen))
            .reduce(|all, shape| match (all, shape) {
                (Shape::Unknown, _) | (_, Shape::Unknown) => Shape::Unknown,
                (all, shape) if all == shape => all,
                _ => Shape::Mixed,
            })
            .unwrap_or(Shape::Unknown)
    }

    pub(super) fn shape(
        &mut self,
        schema: &'a Value,
        seen: &mut Vec<*const Map<String, Value>>,
    ) -> Shape {
        match self.member(schema) {
            Member::Typed(_) => return Shape::Values,
            Member::Values(values) => {
                let objects = values
                    .values
                    .iter()
                    .filter(|value| value.is_object())
                    .count();
                return match objects {
                    0 => Shape::Values,
                    _ if objects == values.values.len() => Shape::Objects,
                    _ => Shape::Unknown,
                };
            }
            Member::Untyped(_) => return Shape::Unknown,
            Member::Unlimited | Member::Other => {}
        }
        let Some(map) = self.target(schema).and_then(Value::as_object) else {
            return Shape::Unknown;
        };
        match map.get("type").and_then(Value::as_str) {
            Some("object") => return Shape::Objects,
            Some(_) => return Shape::Values,
            None => {}
        }
        if let Some(shape) = self.shapes.get(&ptr::from_ref(map)) {
            return *shape;
        }
        if seen.contains(&ptr::from_ref(map)) {
            return Shape::Unknown;
        }
        seen.push(map);
        self.step();
        let shape = if let Some(members) = map.get("allOf").and_then(Value::as_array) {
            let limited: Vec<(Limited, Shape)> = members
                .iter()
                .map(|schema| (self.limited(schema), self.shape(schema, seen)))
                .collect();
            let shapes: Vec<Shape> = limited
                .iter()
                .filter(|(limited, _)| *limited == Limited::Other)
                .map(|(_, shape)| *shape)
                .collect();
            let limits_objects = limited
                .iter()
                .any(|(limited, _)| *limited == Limited::ObjectsOnly);
            match shapes.as_slice() {
                [] if limits_objects => Shape::Objects,
                [Shape::Mixed] if !limits_objects => Shape::Mixed,
                shapes => [Shape::Objects, Shape::Values]
                    .into_iter()
                    .find(|shape| shapes.contains(shape))
                    .unwrap_or(Shape::Unknown),
            }
        } else if map.contains_key("properties") {
            Shape::Objects
        } else if let Some((_, members)) = union_of(map) {
            self.union_shape(members, seen)
        } else if OBJECT_KEYS.iter().any(|name| map.contains_key(*name)) {
            Shape::Objects
        } else {
            Shape::Unknown
        };
        seen.pop();
        self.shapes.insert(map, shape);
        shape
    }

    fn applying(
        &mut self,
        limits: &Limits,
        schema: &'a Value,
        seen: &mut HashSet<*const Map<String, Value>>,
        names: &mut BTreeSet<&'static str>,
    ) {
        let kinds: Vec<Kind> = match self.member(schema) {
            Member::Typed(typed) => vec![typed.kind],
            Member::Values(values) => values
                .values
                .iter()
                .filter_map(|value| kind_of(value))
                .collect(),
            Member::Unlimited => Vec::new(),
            Member::Untyped(_) => {
                names.extend(limits.names());
                return;
            }
            Member::Other => {
                let target = self.target(schema).and_then(Value::as_object);
                let nested = target.and_then(|map| {
                    let union = map.get("oneOf").or(map.get("anyOf"))?.as_array()?;
                    (!map.contains_key("allOf")).then_some((map, union))
                });
                match nested {
                    Some((map, union)) if seen.insert(ptr::from_ref(map)) => {
                        for schema in union {
                            self.applying(limits, schema, seen, names);
                        }
                    }
                    Some(_) => {}
                    None => names.extend(limits.names()),
                }
                return;
            }
        };
        for kind in kinds {
            names.extend(limits.clone().for_kind(kind).names());
        }
    }

    pub(super) fn target(&self, schema: &'a Value) -> Option<&'a Value> {
        let mut seen: Vec<&str> = Vec::new();
        let mut schema = schema;
        while let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
            if seen.contains(&reference) {
                return None;
            }
            seen.push(reference);
            schema = resolve_pointer(self.source, reference.strip_prefix('#')?)?;
        }
        Some(schema)
    }

    pub(super) fn accepts_null(&mut self, schema: &'a Value) -> bool {
        let Some(map) = self.target(schema).and_then(Value::as_object) else {
            return false;
        };
        let this = ptr::from_ref(map);
        if let Some(accepts) = self.null_accepted.get(&this) {
            return *accepts;
        }
        let unfinished = self.null_open.get(&this).or(self.null_waiting.get(&this));
        if let Some(depends_on) = unfinished {
            self.null_depends_on = self.null_depends_on.min(*depends_on);
            return false;
        }
        self.step();
        let depth = self.null_open.len();
        let first_waiting = self.null_waiting.len();
        let outer = std::mem::replace(&mut self.null_depends_on, usize::MAX);
        self.null_open.insert(this, depth);
        let list = |name: &str| map.get(name).and_then(Value::as_array);
        let accepts = is_nullable(map)
            || map.get("type").is_some_and(|kind| kind == "null")
            || list("enum").is_some_and(|values| values.contains(&Value::Null))
            || ["oneOf", "anyOf"]
                .into_iter()
                .filter_map(list)
                .flatten()
                .any(|member| self.accepts_null(member))
            || list("allOf").is_some_and(|members| {
                let members: Vec<&'a Value> = members.iter().collect();
                self.all_accept_null(&members)
            });
        self.null_open.remove(&this);
        let depends_on = std::mem::replace(&mut self.null_depends_on, outer);
        if accepts {
            self.null_waiting.truncate(first_waiting);
            self.null_accepted.insert(this, true);
        } else if depends_on >= depth {
            let settled = self.null_waiting.drain(first_waiting..);
            self.null_accepted
                .extend(settled.map(|(schema, _)| (schema, false)));
            self.null_accepted.insert(this, false);
        } else {
            for (_, waits_for) in self.null_waiting.iter_mut().skip(first_waiting) {
                *waits_for = depends_on.min(*waits_for);
            }
            self.null_waiting.insert(this, depends_on);
            self.null_depends_on = outer.min(depends_on);
        }
        accepts
    }

    fn note_untyped(&mut self, map: &Map<String, Value>, at: &str) {
        let shaped = ["$ref", "type", "enum", "allOf"]
            .iter()
            .chain(&SHAPE_KEYS)
            .any(|name| map.contains_key(*name));
        if !shaped {
            let names = Limits::of(map).names();
            self.notes
                .extend(names.into_iter().map(|name| untyped(name, at.to_string())));
        }
    }

    fn fold(
        &mut self,
        map: &'a Map<String, Value>,
        plan: &Plan<'a>,
        written: &mut Map<String, Value>,
        at: &str,
        position: Position,
    ) {
        let Some(Value::Array(members)) = written.get("allOf") else {
            return;
        };
        let members = members.clone();
        let keeps_refs = self.keeps_refs(map, plan);
        let mut unwritten_names = plan.unwritten.clone();
        if keeps_refs {
            unwritten_names.extend(plan.list_refs().flat_map(|list| list.unwritten.clone()));
        }
        let location = |member: usize| {
            if member < members.len() {
                index(&key(at, "allOf"), member)
            } else {
                at.to_string()
            }
        };
        let mut note = |names: &Names, write: fn(&str, String) -> SpecNote| {
            for (member, names) in names {
                self.notes
                    .extend(names.iter().map(|name| write(name, location(*member))));
            }
        };
        if !matches!(plan.class, Member::Untyped(_))
            || position == (Position::Member { constrained: true })
        {
            note(&unwritten_names, unwritten);
        }
        if !matches!(position, Position::Member { .. }) {
            note(&plan.untyped, untyped);
        }
        if plan.absorbs_beside {
            for name in LIMIT_KEYS.iter().chain(&["type", "items"]) {
                written.shift_remove(*name);
            }
        } else if plan.keeps_all(members.len()) {
            return;
        }
        self.changed = true;
        let description = map
            .get("allOf")
            .and_then(Value::as_array)
            .and_then(|members| members.iter().find_map(|schema| schema.get("description")));
        let kept = plan.kept.iter().map(|kept| match kept {
            Kept::Written(member) => members[*member].clone(),
            Kept::Typed(_, Some(list)) if keeps_refs => members[list.member].clone(),
            Kept::Typed(typed, _) => {
                let mut schema = typed.write();
                if let Some(items) = typed.items {
                    schema.insert("items".into(), self.copy(items));
                }
                if let Some(description) = description {
                    schema.insert("description".into(), description.clone());
                }
                Value::Object(schema)
            }
            Kept::Values(values) => values.write(),
        });
        let kept: Vec<Value> = kept.collect();
        if kept.is_empty() {
            written.shift_remove("allOf");
            if let Some(description) = description {
                written
                    .entry("description")
                    .or_insert_with(|| description.clone());
            }
        } else {
            written.insert("allOf".into(), kept.into());
        }
    }

    fn copy(&mut self, items: &'a Value) -> Value {
        if let Some(copy) = self.copies.get(&ptr::from_ref(items)) {
            return copy.clone();
        }
        let notes = self.notes.len();
        let copy = unwrapped(self.rewrite(items, "", Scope::Node, Position::Elsewhere));
        self.notes.truncate(notes);
        self.copies.insert(items, copy.clone());
        copy
    }

    fn keeps_refs(&mut self, map: &'a Map<String, Value>, plan: &Plan<'a>) -> bool {
        if plan.list_refs().next().is_none() {
            return false;
        }
        if let Some(kept) = self.kept_refs.get(&ptr::from_ref(map)) {
            return *kept;
        }
        let kept = self.leads_back(map)
            || self.copied_size(map) > MOST_COPIED
            || plan
                .list_refs()
                .any(|list| depth(&self.copy(list.items)) > DEEPEST_COPY);
        self.kept_refs.insert(map, kept);
        kept
    }

    fn leads_back(&mut self, start: &'a Map<String, Value>) -> bool {
        let mut seen: Vec<*const Map<String, Value>> = Vec::new();
        let mut next = self.copied_lists(start);
        while let Some(map) = next.pop() {
            self.step();
            if ptr::eq(map, start) {
                return true;
            }
            if !seen.contains(&ptr::from_ref(map)) {
                seen.push(map);
                next.extend(self.copied_lists(map));
            }
        }
        false
    }

    fn copied_size(&mut self, map: &'a Map<String, Value>) -> usize {
        if let Some(size) = self.sizes.get(&ptr::from_ref(map)) {
            return *size;
        }
        let Some(plan) = self.plan(map) else {
            return 0;
        };
        let mut size: usize = plan.list_refs().map(|list| nodes(list.items)).sum();
        for inner in self.copied_lists(map) {
            if let Some(plan) = self.plan(inner)
                && !self.keeps_refs(inner, &plan)
            {
                size += self.copied_size(inner);
            }
        }
        self.sizes.insert(map, size);
        size
    }

    fn copied_lists(&mut self, map: &'a Map<String, Value>) -> Vec<&'a Map<String, Value>> {
        let Some(plan) = self.plan(map) else {
            return Vec::new();
        };
        let mut lists = Vec::new();
        for list in plan.list_refs() {
            let inner = match self.lists.get(&ptr::from_ref(list.items)) {
                Some(inner) => inner.clone(),
                None => {
                    let mut inner = Vec::new();
                    self.find_lists(list.items, Scope::Node, &mut inner);
                    let inner = Rc::new(inner);
                    self.lists.insert(list.items, inner.clone());
                    inner
                }
            };
            lists.extend(inner.iter());
        }
        lists
    }

    fn find_lists(
        &mut self,
        value: &'a Value,
        scope: Scope<'_>,
        lists: &mut Vec<&'a Map<String, Value>>,
    ) {
        if !scope.reaches_schemas() {
            return;
        }
        self.step();
        match value {
            Value::Object(map) => {
                if scope.is_node()
                    && let Some(plan) = self.plan(map)
                    && plan.list_refs().next().is_some()
                {
                    lists.push(map);
                }
                for (name, child) in map {
                    self.find_lists(child, scope.field(name, child), lists);
                }
            }
            Value::Array(items) => {
                for child in items {
                    self.find_lists(child, scope.entry(), lists);
                }
            }
            _ => {}
        }
    }

    fn plan(&mut self, map: &'a Map<String, Value>) -> Option<Rc<Plan<'a>>> {
        let written = map.get("allOf").and_then(Value::as_array)?;
        if written.is_empty() || map.contains_key("enum") {
            return None;
        }
        if let Some(plan) = self.plans.get(&ptr::from_ref(map)) {
            return plan.clone();
        }
        self.step();
        self.plans.insert(map, None);
        let mut members: Vec<Member> = written.iter().map(|schema| self.member(schema)).collect();
        let is_object = map.get("type").is_some_and(|kind| kind == "object");
        let says_no_type = members
            .iter()
            .all(|member| matches!(member, Member::Untyped(_)));
        let mut plan = if is_object && says_no_type {
            plan_own_object()
        } else {
            members.extend(beside(map));
            plan_members(written, &members)
        };
        if is_nullable(map) {
            match &mut plan.class {
                Member::Typed(typed) => typed.nullable = true,
                Member::Values(values) => values.nullable = true,
                _ => {}
            }
        }
        let plan = Rc::new(plan);
        self.plans.insert(map, Some(plan.clone()));
        Some(plan)
    }

    fn member(&mut self, schema: &'a Value) -> Member<'a> {
        let Some(map) = self.target(schema).and_then(Value::as_object) else {
            return Member::Other;
        };
        if map.contains_key("properties") {
            return Member::Unlimited;
        }
        if let Some(listed) = map.get("enum").and_then(Value::as_array) {
            return Member::Values(Values::of(map, listed));
        }
        if map
            .get("allOf")
            .and_then(Value::as_array)
            .is_some_and(|members| !members.is_empty())
        {
            return match self.plan(map) {
                Some(plan) => plan.class.clone(),
                None => Member::Other,
            };
        }
        match map.get("type") {
            Some(kind) if kind == "object" || kind == "null" => Member::Unlimited,
            Some(_) if map.contains_key("oneOf") || map.contains_key("anyOf") => Member::Other,
            Some(_) => Typed::of(map).map_or(Member::Other, Member::Typed),
            None if SHAPE_KEYS.iter().any(|name| map.contains_key(*name)) => {
                let object = SHAPE_KEYS
                    .iter()
                    .filter(|name| map.contains_key(**name))
                    .all(|name| OBJECT_KEYS.contains(name));
                if object {
                    Member::Unlimited
                } else {
                    Member::Other
                }
            }
            None => Member::Untyped(Limits::of(map)),
        }
    }
}

pub(super) fn union_of(map: &Map<String, Value>) -> Option<(&'static str, &Vec<Value>)> {
    ["oneOf", "anyOf"]
        .into_iter()
        .find_map(|union| Some((union, map.get(union)?.as_array()?)))
}

fn kind_of(value: &Value) -> Option<Kind> {
    match value {
        Value::String(_) => Some(Kind::String),
        Value::Number(_) => Some(Kind::Number),
        Value::Array(_) => Some(Kind::Array),
        _ => None,
    }
}

pub(super) fn listed(names: &[String]) -> String {
    match names {
        [rest @ .., last] if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

fn unwrapped(schema: Value) -> Value {
    match schema.as_object().map(|map| (map.len(), map.get("allOf"))) {
        Some((1, Some(Value::Array(members)))) => match members.as_slice() {
            [only] if only.get("type").is_some() => only.clone(),
            _ => schema,
        },
        _ => schema,
    }
}

pub(super) fn nodes(value: &Value) -> usize {
    1 + match value {
        Value::Object(map) => map.values().map(nodes).sum(),
        Value::Array(items) => items.iter().map(nodes).sum(),
        _ => 0,
    }
}

pub(super) fn depth(value: &Value) -> usize {
    1 + match value {
        Value::Object(map) => map.values().map(depth).max().unwrap_or_default(),
        Value::Array(items) => items.iter().map(depth).max().unwrap_or_default(),
        _ => 0,
    }
}

fn beside(map: &Map<String, Value>) -> Option<Member<'_>> {
    if map.contains_key("properties") {
        return None;
    }
    if map.contains_key("type") {
        return Typed::of(map).map(Member::Typed);
    }
    let limits = Limits::of(map);
    (limits != Limits::default()).then_some(Member::Untyped(limits))
}

pub(super) fn unwritten(name: &str, location: String) -> SpecNote {
    SpecNote::new(
        format!(
            "`{name}` narrows an allOf member it cannot be written into, so the generated code does not check it"
        ),
        location,
    )
}

fn untyped(name: &str, location: String) -> SpecNote {
    SpecNote::new(
        format!(
            "`{name}` is on a schema without a `type`, so the generated code does not check it"
        ),
        location,
    )
}

struct Group<'a> {
    typed: Typed<'a>,
    members: Vec<usize>,
}

fn grouped<'a>(members: &[Member<'a>]) -> Vec<Group<'a>> {
    let mut groups: Vec<Group> = Vec::new();
    for (at, member) in members.iter().enumerate() {
        let Member::Typed(typed) = member else {
            continue;
        };
        let merged = groups
            .iter_mut()
            .find_map(|group| group.typed.both(typed).map(|both| (group, both)));
        match merged {
            Some((group, both)) => {
                group.typed = both;
                group.members.push(at);
            }
            None => groups.push(Group {
                typed: typed.clone(),
                members: vec![at],
            }),
        }
    }
    groups
}

fn constrain(groups: &mut [Group], limits: &Limits) -> Vec<&'static str> {
    let mut left = limits.names();
    let mut refused = Vec::new();
    for group in groups {
        let mut applying = limits.clone().for_kind(group.typed.kind);
        applying.keep(&left);
        let names = applying.names();
        let failed = group.typed.limits.tighten(applying).names();
        left.retain(|name| !names.contains(name) || failed.contains(name));
        refused.extend(failed);
    }
    left.retain(|name| refused.contains(name));
    left
}

fn plan_own_object<'a>() -> Plan<'a> {
    Plan {
        class: Member::Unlimited,
        kept: Vec::new(),
        unwritten: Vec::new(),
        untyped: Vec::new(),
        absorbs_beside: false,
    }
}

fn plan_members<'a>(written: &[Value], members: &[Member<'a>]) -> Plan<'a> {
    let untyped = || {
        members
            .iter()
            .enumerate()
            .filter_map(|(at, member)| match member {
                Member::Untyped(limits) => Some((at, limits)),
                _ => None,
            })
    };
    if untyped().count() == members.len() {
        let mut merged = Limits::default();
        let unwritten = untyped()
            .map(|(at, limits)| (at, merged.tighten(limits.clone()).names()))
            .collect();
        return Plan {
            class: Member::Untyped(merged),
            kept: vec![Kept::Written(0)],
            unwritten,
            untyped: untyped().map(|(at, limits)| (at, limits.names())).collect(),
            absorbs_beside: false,
        };
    }
    if members
        .iter()
        .any(|member| matches!(member, Member::Values(_)))
    {
        return plan_values(written, members);
    }
    let mut groups = grouped(members);
    let has_other = members.iter().any(|member| matches!(member, Member::Other));
    let unwritten = untyped()
        .map(|(at, limits)| {
            let names = if !groups.is_empty() {
                constrain(&mut groups, limits)
            } else if has_other {
                limits.names()
            } else {
                Vec::new()
            };
            (at, names)
        })
        .collect();
    let has_unlimited = members
        .iter()
        .any(|member| matches!(member, Member::Unlimited));
    let class = match groups.as_slice() {
        [group] if !has_other && !has_unlimited => Member::Typed(Typed {
            exact: true,
            ..group.typed.clone()
        }),
        [] if !has_other => Member::Unlimited,
        _ => Member::Other,
    };
    Plan {
        class,
        absorbs_beside: !groups.is_empty() && members.len() > written.len(),
        kept: lay_out(written, members, groups),
        unwritten,
        untyped: Vec::new(),
    }
}

fn lay_out<'a>(written: &[Value], members: &[Member<'a>], groups: Vec<Group<'a>>) -> Vec<Kept<'a>> {
    let mut kept: Vec<(usize, Kept)> = members[..written.len()]
        .iter()
        .enumerate()
        .filter(|(_, member)| !matches!(member, Member::Typed(_) | Member::Untyped(_)))
        .map(|(at, _)| (at, Kept::Written(at)))
        .collect();
    for group in groups {
        let own = group
            .members
            .iter()
            .copied()
            .filter(|at| *at < written.len());
        let as_written = own.clone().find(
            |at| matches!(&members[*at], Member::Typed(typed) if group.typed.is_written_as(typed)),
        );
        kept.push(match as_written {
            Some(at) => (at, Kept::Written(at)),
            None => {
                let list = own
                    .filter(|at| {
                        written[*at]
                            .get("$ref")
                            .or(written[*at].get("allOf"))
                            .is_some()
                    })
                    .find_map(|at| match &members[at] {
                        Member::Typed(typed) => list_ref(at, typed, members),
                        _ => None,
                    });
                (group.members[0], Kept::Typed(group.typed, list))
            }
        });
    }
    kept.sort_by_key(|(at, _)| *at);
    kept.into_iter().map(|(_, kept)| kept).collect()
}

fn list_ref<'a>(member: usize, typed: &Typed<'a>, members: &[Member<'a>]) -> Option<ListRef<'a>> {
    let items = typed.items?;
    let unwritten = members
        .iter()
        .enumerate()
        .filter(|(at, _)| *at != member)
        .filter_map(|(at, other)| {
            let limits = match other {
                Member::Untyped(limits) => limits.clone().for_kind(Kind::Array),
                Member::Typed(other) => other.limits.clone(),
                _ => return None,
            };
            let mut both = typed.limits.clone();
            both.tighten(limits.clone());
            (both != typed.limits).then(|| (at, limits.names()))
        })
        .collect();
    Some(ListRef {
        member,
        items,
        unwritten,
    })
}

fn plan_values<'a>(written: &[Value], members: &[Member<'a>]) -> Plan<'a> {
    let listed: Vec<(usize, &Values)> = members
        .iter()
        .enumerate()
        .filter_map(|(at, member)| match member {
            Member::Values(values) => Some((at, values)),
            _ => None,
        })
        .collect();
    let (first, own) = listed[0];
    let accepted = |value: &Value| {
        members.iter().all(|member| match member {
            Member::Untyped(limits) => limits.accepts(value),
            Member::Typed(typed) => typed.accepts(value),
            Member::Values(values) => values.lists(value),
            _ => true,
        })
    };
    let allowed = Values {
        schema: own.schema,
        values: own
            .values
            .iter()
            .copied()
            .filter(|value| accepted(value))
            .collect(),
        nullable: members.iter().all(|member| match member {
            Member::Typed(typed) => typed.nullable,
            Member::Values(values) => values.nullable,
            _ => true,
        }),
    };
    let absorbs_beside = members.len() > written.len();
    if allowed.values.is_empty() {
        return plan_impossible(written, members, own, absorbs_beside);
    }
    let lists_text = allowed.values.iter().any(|value| value.is_string());
    let unwritten = members
        .iter()
        .enumerate()
        .filter_map(|(at, member)| {
            let (Member::Untyped(limits) | Member::Typed(Typed { limits, .. })) = member else {
                return None;
            };
            let mut names = limits.names();
            names.retain(|name| lists_text && ["format", "pattern"].contains(name));
            Some((at, names))
        })
        .collect();
    let as_written = listed.iter().find(|(_, values)| {
        values.values.len() == allowed.values.len() && values.nullable == allowed.nullable
    });
    let mut kept = Vec::new();
    let mut only = true;
    for (at, member) in members[..written.len()].iter().enumerate() {
        match member {
            Member::Untyped(_) | Member::Typed(_) => {}
            Member::Values(_) => match as_written {
                Some((same, _)) if *same == at => kept.push(Kept::Written(at)),
                None if at == first => kept.push(Kept::Values(allowed.clone())),
                _ => {}
            },
            _ => {
                only = false;
                kept.push(Kept::Written(at));
            }
        }
    }
    Plan {
        class: if only {
            Member::Values(allowed)
        } else {
            Member::Other
        },
        kept,
        unwritten,
        untyped: Vec::new(),
        absorbs_beside,
    }
}

fn plan_impossible<'a>(
    written: &[Value],
    members: &[Member<'a>],
    own: &Values<'a>,
    absorbs_beside: bool,
) -> Plan<'a> {
    let mut groups = grouped(members);
    let mut unwritten = Vec::new();
    for (at, member) in members.iter().enumerate() {
        let Member::Untyped(limits) = member else {
            continue;
        };
        if groups.is_empty() && *limits != Limits::default() {
            let numbers = own.values.iter().any(|value| value.is_number());
            groups.push(Group {
                typed: Typed {
                    kind: if numbers { Kind::Number } else { Kind::String },
                    nullable: own.nullable,
                    items: None,
                    limits: Limits::default(),
                    exact: true,
                },
                members: vec![at],
            });
        }
        unwritten.push((at, constrain(&mut groups, limits)));
    }
    Plan {
        class: Member::Other,
        kept: lay_out(written, members, groups),
        unwritten,
        untyped: Vec::new(),
        absorbs_beside,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(first: Value, next: impl Fn(Value, usize) -> Value, depth: usize) -> Value {
        let mut schemas = Map::new();
        schemas.insert("T0".into(), first);
        for at in 1..=depth {
            let below = json!({ "$ref": format!("#/components/schemas/T{}", at - 1) });
            schemas.insert(format!("T{at}"), next(below, at));
        }
        json!({ "components": { "schemas": schemas } })
    }

    fn folded(doc: &Value) -> (Value, Vec<SpecNote>, usize) {
        let mut fold = Fold::of(doc);
        let written = fold.rewrite(doc, "", Scope::Document, Position::Elsewhere);
        (written, fold.notes, fold.steps)
    }

    fn assert_steady(shape: &str, build: impl Fn(usize) -> Value, deepest: Value) {
        let (_, _, half) = folded(&build(50));
        let (written, notes, steps) = folded(&build(100));
        assert_eq!(notes, [], "{shape}");
        assert_eq!(written["components"]["schemas"]["T100"], deepest, "{shape}");
        assert!(
            steps <= half * 5,
            "{shape} took {half} steps at depth 50 and {steps} at depth 100"
        );
    }

    #[test]
    fn work_stays_in_proportion_to_the_depth_of_a_chain() {
        let text = || json!({ "type": "string" });
        let list = || json!({ "type": "array", "items": { "type": "string" } });
        let below = |at: usize| json!({ "$ref": format!("#/components/schemas/T{at}") });
        assert_steady(
            "object inheritance",
            |depth| {
                chain(
                    json!({ "type": "object", "properties": { "p0": text() } }),
                    |below, at| json!({ "allOf": [below, { "type": "object", "properties": { format!("p{at}"): text() } }] }),
                    depth,
                )
            },
            json!({ "allOf": [below(99), { "type": "object", "properties": { "p100": text() } }] }),
        );
        assert_steady(
            "described refs",
            |depth| {
                chain(
                    text(),
                    |below, _| json!({ "allOf": [below, { "description": "d" }] }),
                    depth,
                )
            },
            json!({ "allOf": [below(99)] }),
        );
        assert_steady(
            "minLength",
            |depth| {
                chain(
                    text(),
                    |below, at| json!({ "allOf": [below, { "minLength": at }] }),
                    depth,
                )
            },
            json!({ "allOf": [{ "type": "string", "minLength": 100 }] }),
        );
        assert_steady(
            "maxLength",
            |depth| {
                chain(
                    text(),
                    |below, at| json!({ "allOf": [below, { "maxLength": 1000 - at }] }),
                    depth,
                )
            },
            json!({ "allOf": [{ "type": "string", "maxLength": 900 }] }),
        );
        assert_steady(
            "the same ref twice",
            |depth| {
                chain(
                    text(),
                    |below, at| json!({ "allOf": [below, below, { "minLength": at }] }),
                    depth,
                )
            },
            json!({ "allOf": [{ "type": "string", "minLength": 100 }] }),
        );
        assert_steady(
            "constrained lists",
            |depth| {
                chain(
                    list(),
                    |below, at| json!({ "allOf": [below, { "maxItems": 1000 - at }] }),
                    depth,
                )
            },
            json!({ "allOf": [{ "type": "array", "maxItems": 900, "items": { "type": "string" } }] }),
        );
        assert_steady(
            "lists of constrained lists",
            |depth| {
                chain(
                    list(),
                    |below, at| json!({ "type": "array", "items": { "allOf": [below, { "maxItems": at }] } }),
                    depth,
                )
            },
            json!({ "type": "array", "items": { "allOf": [(1..100).fold(
                json!({ "type": "array", "maxItems": 1, "items": { "type": "string" } }),
                |inner, at| json!({ "type": "array", "maxItems": at + 1, "items": inner }),
            )] } }),
        );
    }

    #[test]
    fn work_stays_in_proportion_to_the_depth_of_nested_all_ofs() {
        let nested = |depth: usize| {
            let schema = (1..=depth).fold(
                json!({ "type": "string" }),
                |inner, at| json!({ "allOf": [inner, { "minLength": at }] }),
            );
            json!({ "components": { "schemas": { "Deep": schema } } })
        };
        let (_, _, half) = folded(&nested(50));
        let (written, notes, steps) = folded(&nested(100));
        assert_eq!(notes, []);
        assert_eq!(
            written["components"]["schemas"]["Deep"],
            json!({ "allOf": [{ "type": "string", "minLength": 100 }] })
        );
        assert!(steps <= half * 5, "{half} steps, then {steps}");
    }

    #[test]
    fn a_list_too_large_or_too_deep_to_copy_stays_a_ref_with_a_note() {
        let list = || json!({ "type": "array", "items": { "type": "string" } });
        let deep = chain(
            list(),
            |below, _| json!({ "type": "array", "items": { "allOf": [below, { "maxItems": 2 }] } }),
            200,
        );
        let large = chain(
            list(),
            |below, _| {
                json!({ "type": "array", "items": { "type": "object", "properties": {
                    "a": { "allOf": [below, { "maxItems": 2 }] },
                    "b": { "allOf": [below, { "maxItems": 3 }] },
                } } })
            },
            100,
        );
        for (doc, noted) in [(deep, 1), (large, 18)] {
            let (written, notes, _) = folded(&doc);
            assert_eq!(notes.len(), noted, "{notes:#?}");
            for note in notes {
                assert!(note.message.starts_with("`maxItems` narrows"), "{note:?}");
                let pointer = note.location.replace(".allOf[1]", "").replace('.', "/");
                let kept = &written.pointer(&format!("/{pointer}")).unwrap()["allOf"];
                assert!(kept[0].get("$ref").is_some(), "{kept}");
            }
        }
    }
}
