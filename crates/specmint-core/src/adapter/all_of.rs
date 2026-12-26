use std::ptr;

use serde_json::{Map, Value, json};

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

const SCHEMA_KEYS: [&str; 5] = ["schema", "items", "additionalProperties", "oneOf", "anyOf"];

const SCHEMA_MAPS: [&str; 5] = [
    "schemas",
    "properties",
    "patternProperties",
    "definitions",
    "$defs",
];

pub(super) struct Folded {
    pub doc: Value,
    pub notes: Vec<SpecNote>,
}

pub(super) fn fold_all_of_constraints(doc: &Value) -> Option<Folded> {
    let (mut folded, mut notes) = keep_endless_refs(doc);
    let mut changed = !notes.is_empty();
    let mut first = true;
    loop {
        let source = folded.clone();
        let mut fold = Fold::of(&source);
        fold.visit(
            &mut folded,
            String::new(),
            Scope::Document,
            Position::Elsewhere,
        );
        if first {
            notes.append(&mut fold.notes);
            first = false;
        }
        if !fold.changed {
            break;
        }
        changed = true;
    }
    (changed || !notes.is_empty()).then_some(Folded { doc: folded, notes })
}

struct NarrowedList<'a> {
    schema: &'a Map<String, Value>,
    pointer: String,
    targets: Vec<&'a Value>,
    kept: Value,
    notes: Vec<SpecNote>,
}

fn keep_endless_refs(doc: &Value) -> (Value, Vec<SpecNote>) {
    let mut lists = Vec::new();
    narrowed_lists(
        &Fold::of(doc),
        doc,
        String::new(),
        String::new(),
        Scope::Document,
        &mut lists,
    );
    let reached: Vec<Vec<usize>> = lists
        .iter()
        .map(|list| {
            (0..lists.len())
                .filter(|at| {
                    list.targets
                        .iter()
                        .any(|target| holds(target, lists[*at].schema))
                })
                .collect()
        })
        .collect();
    let mut kept = doc.clone();
    let mut notes = Vec::new();
    for (at, list) in lists.into_iter().enumerate() {
        if !leads_back(at, &reached) {
            continue;
        }
        if let Some(Value::Object(schema)) = kept.pointer_mut(&list.pointer) {
            remove_beside(schema);
            schema.insert("allOf".into(), Value::Array(vec![list.kept]));
        }
        notes.extend(list.notes);
    }
    (kept, notes)
}

fn narrowed_lists<'a>(
    fold: &Fold<'a>,
    value: &'a Value,
    at: String,
    pointer: String,
    scope: Scope<'_>,
    lists: &mut Vec<NarrowedList<'a>>,
) {
    if !scope.reaches_schemas() {
        return;
    }
    match value {
        Value::Object(map) => {
            if scope.is_node() {
                lists.extend(fold.narrowed_list(map, &at, &pointer));
            }
            for (name, child) in map {
                let token = name.replace('~', "~0").replace('/', "~1");
                narrowed_lists(
                    fold,
                    child,
                    key(&at, name),
                    format!("{pointer}/{token}"),
                    scope.field(name, child),
                    lists,
                );
            }
        }
        Value::Array(items) => {
            for (i, child) in items.iter().enumerate() {
                narrowed_lists(
                    fold,
                    child,
                    index(&at, i),
                    format!("{pointer}/{i}"),
                    scope.entry(),
                    lists,
                );
            }
        }
        _ => {}
    }
}

fn holds(value: &Value, schema: &Map<String, Value>) -> bool {
    match value {
        Value::Object(map) => {
            ptr::eq(map, schema) || map.values().any(|child| holds(child, schema))
        }
        Value::Array(items) => items.iter().any(|child| holds(child, schema)),
        _ => false,
    }
}

fn leads_back(start: usize, reached: &[Vec<usize>]) -> bool {
    let mut seen = vec![false; reached.len()];
    let mut next = reached[start].clone();
    while let Some(at) = next.pop() {
        if at == start {
            return true;
        }
        if !seen[at] {
            seen[at] = true;
            next.extend(&reached[at]);
        }
    }
    false
}

fn remove_beside(schema: &mut Map<String, Value>) {
    for name in LIMIT_KEYS.iter().chain(&["type", "items"]) {
        schema.shift_remove(*name);
    }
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
    pattern: Option<String>,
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
            pattern: text("pattern"),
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
            ("pattern", self.pattern.is_some()),
        ]
        .into_iter()
        .filter_map(|(name, set)| set.then_some(name))
        .collect()
    }

    fn clear(&mut self, name: &str) {
        match name {
            "format" => self.format = None,
            "minimum" => self.minimum = None,
            "maximum" => self.maximum = None,
            "multipleOf" => self.multiple_of = None,
            "minLength" => self.length.0 = None,
            "maxLength" => self.length.1 = None,
            "minItems" => self.items.0 = None,
            "maxItems" => self.items.1 = None,
            _ => self.pattern = None,
        }
    }

    fn for_kind(self, kind: Kind) -> Self {
        let none = Self::default();
        match kind {
            Kind::String => Self {
                format: self.format,
                length: self.length,
                pattern: self.pattern,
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
                minimum: self.minimum.map(|bound| whole(bound, f64::ceil)),
                maximum: self.maximum.map(|bound| whole(bound, f64::floor)),
                multiple_of: self
                    .multiple_of
                    .filter(|step| (1.0 / step).fract() != 0.0 || *step == 1.0),
                ..none
            },
            Kind::Array => Self {
                items: self.items,
                ..none
            },
            Kind::Boolean => none,
        }
    }

    fn tighten(&mut self, other: Self) -> Vec<&'static str> {
        self.minimum = tighter(self.minimum, other.minimum, |a, b| a > b);
        self.maximum = tighter(self.maximum, other.maximum, |a, b| a < b);
        self.length = tighter_counts(self.length, other.length);
        self.items = tighter_counts(self.items, other.items);
        [
            (
                "format",
                merge(&mut self.format, other.format, |a, b| {
                    (a == b).then(|| a.clone())
                }),
            ),
            (
                "multipleOf",
                merge(&mut self.multiple_of, other.multiple_of, |a, b| {
                    common_multiple(*a, *b)
                }),
            ),
            (
                "pattern",
                merge(&mut self.pattern, other.pattern, |a, b| {
                    if a == b {
                        Some(a.clone())
                    } else {
                        both_patterns(a, b)
                    }
                }),
            ),
        ]
        .into_iter()
        .filter_map(|(name, merged)| (!merged).then_some(name))
        .collect()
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
        if let Some(pattern) = &self.pattern {
            schema.insert("pattern".into(), json!(pattern));
        }
    }
}

fn is_multiple(number: f64, step: f64) -> bool {
    let steps = number / step;
    (steps - steps.round()).abs() <= f64::EPSILON * 4.0 * steps.abs()
}

fn merge<T>(into: &mut Option<T>, other: Option<T>, both: fn(&T, &T) -> Option<T>) -> bool {
    let Some(other) = other else {
        return true;
    };
    let merged = match into.as_ref() {
        Some(own) => both(own, &other),
        None => Some(other),
    };
    let fits = merged.is_some();
    if fits {
        *into = merged;
    }
    fits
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

fn common_multiple(a: f64, b: f64) -> Option<f64> {
    if (a / b).fract() == 0.0 {
        return Some(a);
    }
    if (b / a).fract() == 0.0 {
        return Some(b);
    }
    let small_whole = |step: f64| step.fract() == 0.0 && step < u32::MAX as f64;
    if !small_whole(a) || !small_whole(b) {
        return None;
    }
    let (mut divisor, mut rest) = (a as u64, b as u64);
    while rest != 0 {
        (divisor, rest) = (rest, divisor % rest);
    }
    Some((a as u64 / divisor * b as u64) as f64)
}

fn both_patterns(a: &str, b: &str) -> Option<String> {
    let numbered = |pattern: &str| {
        pattern
            .as_bytes()
            .windows(2)
            .any(|pair| pair[0] == b'\\' && (pair[1].is_ascii_digit() || pair[1] == b'k'))
            || pattern.contains("(?<")
    };
    (!numbered(a) && !numbered(b)).then(|| format!("^(?=[\\s\\S]*(?:{a}))(?=[\\s\\S]*(?:{b}))"))
}

#[derive(Debug, Clone, PartialEq)]
struct Typed {
    kind: Kind,
    nullable: bool,
    items: Option<Value>,
    limits: Limits,
}

impl Typed {
    fn of(schema: &Map<String, Value>) -> Option<Self> {
        let kind = Kind::of(schema)?;
        Some(Self {
            kind,
            nullable: schema.get("nullable") == Some(&Value::Bool(true)),
            items: schema.get("items").cloned(),
            limits: Limits::of(schema).for_kind(kind),
        })
    }

    fn both(self, other: Self) -> Option<Self> {
        let kind = self.kind.both(other.kind)?;
        let mut limits = self.limits;
        if !limits.tighten(other.limits).is_empty() {
            return None;
        }
        Some(Self {
            kind,
            nullable: self.nullable && other.nullable,
            items: either(self.items, other.items)?,
            limits: limits.for_kind(kind),
        })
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
        if let Some(items) = &self.items {
            schema.insert("items".into(), items.clone());
        }
        self.limits.write(&mut schema, self.kind);
        schema
    }
}

fn either<T: PartialEq>(a: Option<T>, b: Option<T>) -> Option<Option<T>> {
    match (a, b) {
        (Some(a), Some(b)) if a != b => None,
        (a, b) => Some(a.or(b)),
    }
}

#[derive(Debug, Clone)]
enum Member {
    Untyped(Limits),
    Typed(Typed),
    Values(Map<String, Value>),
    Unlimited,
    Other,
}

struct Fold<'a> {
    source: &'a Value,
    notes: Vec<SpecNote>,
    changed: bool,
}

struct Outcome {
    members: Vec<Value>,
    unwritten: Vec<(usize, Vec<&'static str>)>,
    untyped: Vec<(usize, Vec<&'static str>)>,
    absorbs_beside: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Position {
    Schema,
    Member,
    Elsewhere,
}

impl Position {
    fn of_field(scope: Scope<'_>, name: &str) -> Self {
        let schema = match scope {
            Scope::NameMap { kind, .. } => SCHEMA_MAPS.contains(&kind),
            _ if scope.is_node() && name == "allOf" => return Self::Member,
            _ => scope.is_node() && SCHEMA_KEYS.contains(&name),
        };
        if schema {
            Self::Schema
        } else {
            Self::Elsewhere
        }
    }
}

impl<'a> Fold<'a> {
    fn of(source: &'a Value) -> Self {
        Self {
            source,
            notes: Vec::new(),
            changed: false,
        }
    }

    fn visit(&mut self, value: &mut Value, at: String, scope: Scope<'_>, position: Position) {
        if !scope.reaches_schemas() {
            return;
        }
        match value {
            Value::Object(map) => {
                for (name, child) in map.iter_mut() {
                    let child_scope = scope.field(name, child);
                    let child_position = Position::of_field(scope, name);
                    self.visit(child, key(&at, name), child_scope, child_position);
                }
                if scope.is_node() {
                    self.fold(map, &at, position);
                }
            }
            Value::Array(items) => {
                for (i, child) in items.iter_mut().enumerate() {
                    self.visit(child, index(&at, i), scope.entry(), position);
                }
            }
            _ => {}
        }
    }

    fn fold(&mut self, map: &mut Map<String, Value>, at: &str, position: Position) {
        let Some(outcome) = self.folded(map, &mut Vec::new()) else {
            if position == Position::Schema && !map.contains_key("$ref") {
                let names = match self.untyped(map) {
                    Some(limits) => limits.names(),
                    None => Vec::new(),
                };
                self.notes
                    .extend(names.into_iter().map(|name| untyped(name, at.to_string())));
            }
            return;
        };
        for (member, names) in outcome.unwritten {
            let at = member_location(map, at, member);
            self.notes
                .extend(names.into_iter().map(|name| unwritten(name, at.clone())));
        }
        if position != Position::Member {
            for (member, names) in outcome.untyped {
                let at = member_location(map, at, member);
                self.notes
                    .extend(names.into_iter().map(|name| untyped(name, at.clone())));
            }
        }
        if outcome.absorbs_beside {
            self.changed = true;
            remove_beside(map);
        }
        if map.get("allOf").and_then(Value::as_array) != Some(&outcome.members) {
            self.changed = true;
            map.insert("allOf".into(), Value::Array(outcome.members));
        }
    }

    fn untyped(&self, map: &Map<String, Value>) -> Option<Limits> {
        let shaped = ["type", "enum", "allOf"]
            .iter()
            .chain(&SHAPE_KEYS)
            .any(|name| map.contains_key(*name));
        (!shaped).then(|| Limits::of(map))
    }

    fn narrowed_list(
        &self,
        map: &'a Map<String, Value>,
        at: &str,
        pointer: &str,
    ) -> Option<NarrowedList<'a>> {
        let written = map.get("allOf").and_then(Value::as_array)?;
        let outcome = self.folded(map, &mut Vec::new())?;
        let members = self.members(map, written, &mut Vec::new());
        let (kept, own, targets) =
            written
                .iter()
                .zip(&members)
                .enumerate()
                .find_map(|(i, (schema, member))| {
                    let Member::Typed(typed) = member else {
                        return None;
                    };
                    let mut targets = Vec::new();
                    self.follow(schema, &mut targets);
                    let inlined = typed.kind == Kind::Array
                        && !targets.is_empty()
                        && !outcome.members.contains(schema);
                    inlined.then_some((i, &typed.limits, targets))
                })?;
        let notes = members
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != kept)
            .flat_map(|(i, member)| {
                let limits = match member {
                    Member::Untyped(limits) => limits.clone().for_kind(Kind::Array),
                    Member::Typed(typed) => typed.limits.clone(),
                    _ => Limits::default(),
                };
                let mut both = own.clone();
                both.tighten(limits.clone());
                let names = if both == *own {
                    Vec::new()
                } else {
                    limits.names()
                };
                let at = member_location(map, at, i);
                names
                    .into_iter()
                    .map(move |name| unwritten(name, at.clone()))
            })
            .collect();
        Some(NarrowedList {
            schema: map,
            pointer: pointer.to_string(),
            targets,
            kept: written[kept].clone(),
            notes,
        })
    }

    fn follow(&self, schema: &'a Value, targets: &mut Vec<&'a Value>) {
        if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
            let target = reference
                .strip_prefix('#')
                .and_then(|pointer| resolve_pointer(self.source, pointer));
            if let Some(target) = target
                && !targets.iter().any(|seen| ptr::eq(*seen, target))
            {
                targets.push(target);
                self.follow(target, targets);
            }
        } else if let Some(members) = schema.get("allOf").and_then(Value::as_array) {
            for member in members {
                self.follow(member, targets);
            }
        }
    }

    fn members(
        &self,
        map: &Map<String, Value>,
        written: &[Value],
        seen: &mut Vec<String>,
    ) -> Vec<Member> {
        written
            .iter()
            .map(|schema| self.member(schema, seen))
            .chain(self.beside(map))
            .collect()
    }

    fn member(&self, schema: &Value, seen: &mut Vec<String>) -> Member {
        let Some(map) = schema.as_object() else {
            return Member::Other;
        };
        if let Some(reference) = map.get("$ref").and_then(Value::as_str) {
            let Some(target) = reference
                .strip_prefix('#')
                .filter(|_| !seen.iter().any(|name| name == reference))
                .and_then(|pointer| resolve_pointer(self.source, pointer))
            else {
                return Member::Other;
            };
            seen.push(reference.to_string());
            let member = self.member(target, seen);
            seen.pop();
            return member;
        }
        if map.contains_key("properties") {
            return Member::Unlimited;
        }
        if map.get("enum").is_some_and(Value::is_array) {
            return Member::Values(map.clone());
        }
        if let Some(all_of) = map.get("allOf").and_then(Value::as_array) {
            if let Some((limits, _)) = all_untyped(&self.members(map, all_of, seen)) {
                return Member::Untyped(limits);
            }
            let folded = self.folded(map, seen).map(|outcome| outcome.members);
            return match folded.as_ref().unwrap_or(all_of).as_slice() {
                [only] => self.member(only, seen),
                many => {
                    let objects = many
                        .iter()
                        .all(|item| matches!(self.member(item, seen), Member::Unlimited));
                    if objects {
                        Member::Unlimited
                    } else {
                        Member::Other
                    }
                }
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

    fn beside(&self, map: &Map<String, Value>) -> Option<Member> {
        if map.contains_key("properties") || map.contains_key("oneOf") || map.contains_key("anyOf")
        {
            return None;
        }
        if map.contains_key("type") {
            return Typed::of(map).map(Member::Typed);
        }
        let limits = Limits::of(map);
        (!limits.names().is_empty()).then_some(Member::Untyped(limits))
    }

    fn folded(&self, map: &Map<String, Value>, seen: &mut Vec<String>) -> Option<Outcome> {
        let written = map.get("allOf").and_then(Value::as_array)?;
        if written.is_empty() || map.contains_key("enum") {
            return None;
        }
        fold_members(written, &self.members(map, written, seen))
    }
}

fn unwritten(name: &str, location: String) -> SpecNote {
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

fn member_location(map: &Map<String, Value>, at: &str, member: usize) -> String {
    let written = map
        .get("allOf")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    if member < written {
        index(&key(at, "allOf"), member)
    } else {
        at.to_string()
    }
}

type Names = Vec<(usize, Vec<&'static str>)>;

fn all_untyped(members: &[Member]) -> Option<(Limits, Names)> {
    let mut merged = Limits::default();
    let mut unwritten = Vec::new();
    for (at, member) in members.iter().enumerate() {
        let Member::Untyped(limits) = member else {
            return None;
        };
        unwritten.push((at, merged.tighten(limits.clone())));
    }
    Some((merged, unwritten))
}

struct Group {
    typed: Typed,
    members: Vec<usize>,
}

fn grouped(members: &[Member]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (at, member) in members.iter().enumerate() {
        let Member::Typed(typed) = member else {
            continue;
        };
        let merged = groups.iter_mut().find_map(|group| {
            let both = group.typed.clone().both(typed.clone())?;
            Some((group, both))
        });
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
    let mut left = limits.clone();
    let mut failed = Vec::new();
    for group in groups {
        let applying = left.clone().for_kind(group.typed.kind);
        let names = applying.names();
        let refused = group.typed.limits.tighten(applying);
        for name in names {
            if refused.contains(&name) {
                if !failed.contains(&name) {
                    failed.push(name);
                }
            } else {
                left.clear(name);
                failed.retain(|refused| *refused != name);
            }
        }
    }
    failed
}

fn fold_members(written: &[Value], members: &[Member]) -> Option<Outcome> {
    if members
        .iter()
        .any(|member| matches!(member, Member::Values(_)))
    {
        return fold_into_values(written, members);
    }
    if let Some((limits, unwritten)) = all_untyped(members) {
        let kept = if limits == Limits::default() {
            1
        } else {
            written.len()
        };
        let untyped = members
            .iter()
            .enumerate()
            .filter_map(|(at, member)| match member {
                Member::Untyped(limits) => Some((at, limits.names())),
                _ => None,
            })
            .collect();
        return Some(Outcome {
            members: written[..kept].to_vec(),
            unwritten,
            untyped,
            absorbs_beside: false,
        });
    }
    let mut groups = grouped(members);
    let has_other = members.iter().any(|member| matches!(member, Member::Other));
    let mut unwritten = Vec::new();
    for (at, member) in members.iter().enumerate() {
        if let Member::Untyped(limits) = member {
            if !groups.is_empty() {
                unwritten.push((at, constrain(&mut groups, limits)));
            } else if has_other {
                unwritten.push((at, limits.names()));
            }
        }
    }
    let description = written.iter().find_map(|schema| schema.get("description"));
    let inline = |typed: &Typed| {
        let mut schema = typed.write();
        if let Some(description) = description {
            schema.insert("description".into(), description.clone());
        }
        Value::Object(schema)
    };
    let mut kept = Vec::new();
    for (at, schema) in written.iter().enumerate() {
        match &members[at] {
            Member::Untyped(_) => {}
            Member::Typed(_) => {
                let Some(group) = groups.iter().find(|group| group.members.contains(&at)) else {
                    continue;
                };
                let meets = |member: &&usize| {
                    **member < written.len()
                        && matches!(&members[**member], Member::Typed(typed) if *typed == group.typed)
                };
                match group.members.iter().find(meets) {
                    Some(member) if *member == at => kept.push(schema.clone()),
                    None if group.members[0] == at => kept.push(inline(&group.typed)),
                    _ => {}
                }
            }
            _ => kept.push(schema.clone()),
        }
    }
    let beside_only = groups
        .iter()
        .filter(|group| group.members[0] >= written.len());
    kept.extend(beside_only.map(|group| inline(&group.typed)));
    Some(Outcome {
        members: kept,
        unwritten,
        untyped: Vec::new(),
        absorbs_beside: !groups.is_empty() && members.len() > written.len(),
    })
}

fn fold_into_values(written: &[Value], members: &[Member]) -> Option<Outcome> {
    let accepted = |value: &Value| {
        members.iter().all(|member| match member {
            Member::Untyped(limits) => limits.accepts(value),
            Member::Typed(typed) => typed.accepts(value),
            _ => true,
        })
    };
    let lists_text = members.iter().any(|member| match member {
        Member::Values(target) => target
            .get("enum")
            .and_then(Value::as_array)
            .is_some_and(|values| values.iter().any(Value::is_string)),
        _ => false,
    });
    let unwritten = members
        .iter()
        .enumerate()
        .filter(|(_, member)| match member {
            Member::Untyped(limits) | Member::Typed(Typed { limits, .. }) => {
                lists_text && limits.pattern.is_some()
            }
            _ => false,
        })
        .map(|(at, _)| (at, vec!["pattern"]))
        .collect();
    let mut kept = Vec::new();
    for (at, schema) in written.iter().enumerate() {
        match &members[at] {
            Member::Untyped(_) | Member::Typed(_) => {}
            Member::Values(target) => {
                let values = target.get("enum")?.as_array()?;
                let allowed: Vec<Value> = values
                    .iter()
                    .filter(|value| accepted(value))
                    .cloned()
                    .collect();
                if allowed.iter().all(Value::is_null) {
                    return None;
                }
                if allowed.len() == values.len() {
                    kept.push(schema.clone());
                } else {
                    let mut narrowed = target.clone();
                    narrowed.insert("enum".into(), Value::Array(allowed));
                    kept.push(Value::Object(narrowed));
                }
            }
            _ => kept.push(schema.clone()),
        }
    }
    Some(Outcome {
        members: kept,
        unwritten,
        untyped: Vec::new(),
        absorbs_beside: false,
    })
}
