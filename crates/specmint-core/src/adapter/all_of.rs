use serde_json::{Map, Value, json};

use super::validate::{NAME_MAPS, SpecNote, index, is_literal_key, key, resolve_pointer};

const PASSES: usize = 3;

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

pub(super) struct Folded {
    pub doc: Value,
    pub notes: Vec<SpecNote>,
}

pub(super) fn fold_all_of_constraints(doc: &Value) -> Option<Folded> {
    let mut folded = doc.clone();
    let mut notes = Vec::new();
    let mut changed = false;
    for pass in 0..PASSES {
        let source = folded.clone();
        let mut fold = Fold {
            source: &source,
            notes: Vec::new(),
            changed: false,
        };
        fold.visit(&mut folded, String::new(), false);
        if pass == 0 {
            notes = fold.notes;
        }
        if !fold.changed {
            break;
        }
        changed = true;
    }
    (changed || !notes.is_empty()).then_some(Folded { doc: folded, notes })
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
        Self {
            minimum: bound("minimum", "exclusiveMinimum"),
            maximum: bound("maximum", "exclusiveMaximum"),
            multiple_of: schema
                .get("multipleOf")
                .and_then(Value::as_f64)
                .filter(|step| *step > 0.0),
            length: (count("minLength"), count("maxLength")),
            items: (count("minItems"), count("maxItems")),
            pattern: schema
                .get("pattern")
                .and_then(Value::as_str)
                .map(str::to_string),
        }
    }

    fn names(&self) -> Vec<&'static str> {
        [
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

    fn for_kind(self, kind: Kind) -> Self {
        let none = Self::default();
        match kind {
            Kind::String => Self {
                length: self.length,
                pattern: self.pattern,
                ..none
            },
            Kind::Number => Self {
                minimum: self.minimum,
                maximum: self.maximum,
                multiple_of: self.multiple_of,
                ..none
            },
            Kind::Integer => Self {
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

    fn tightened(self, other: Self) -> Result<Self, &'static str> {
        Ok(Self {
            minimum: tighter(self.minimum, other.minimum, |a, b| a > b),
            maximum: tighter(self.maximum, other.maximum, |a, b| a < b),
            multiple_of: match (self.multiple_of, other.multiple_of) {
                (Some(a), Some(b)) => Some(common_multiple(a, b).ok_or("multipleOf")?),
                (a, b) => a.or(b),
            },
            length: tighter_counts(self.length, other.length),
            items: tighter_counts(self.items, other.items),
            pattern: match (self.pattern, other.pattern) {
                (Some(a), Some(b)) if a != b => Some(both_patterns(&a, &b).ok_or("pattern")?),
                (a, b) => a.or(b),
            },
        })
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
                        .is_none_or(|step| (number / step).fract() == 0.0)
            }
            _ => true,
        }
    }

    fn write(&self, schema: &mut Map<String, Value>, kind: Kind) {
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
    format: Option<String>,
    nullable: bool,
    items: Option<Value>,
    limits: Limits,
}

impl Typed {
    fn of(schema: &Map<String, Value>) -> Option<Self> {
        let kind = Kind::of(schema)?;
        Some(Self {
            kind,
            format: schema
                .get("format")
                .and_then(Value::as_str)
                .map(str::to_string),
            nullable: schema.get("nullable") == Some(&Value::Bool(true)),
            items: schema.get("items").cloned(),
            limits: Limits::of(schema).for_kind(kind),
        })
    }

    fn both(self, other: Self) -> Option<Self> {
        let kind = self.kind.both(other.kind)?;
        let limits = self.limits.tightened(other.limits).ok()?;
        Some(Self {
            kind,
            format: either(self.format, other.format)?,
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
        if let Some(format) = &self.format {
            schema.insert("format".into(), json!(format));
        }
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
    Object,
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
}

impl Fold<'_> {
    fn visit(&mut self, value: &mut Value, at: String, names: bool) {
        match value {
            Value::Object(map) => {
                for (name, child) in map.iter_mut() {
                    if !names && is_literal_key(name) {
                        continue;
                    }
                    let child_names =
                        !names && child.is_object() && NAME_MAPS.contains(&name.as_str());
                    self.visit(child, key(&at, name), child_names);
                }
                if names {
                    return;
                }
                let Some(outcome) = self.folded(map, &mut Vec::new()) else {
                    return;
                };
                let all_of = key(&at, "allOf");
                let written = map
                    .get("allOf")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                for (member, names) in outcome.unwritten {
                    let at = if member < written {
                        index(&all_of, member)
                    } else {
                        at.clone()
                    };
                    self.notes
                        .extend(names.into_iter().map(|name| unwritten(name, at.clone())));
                }
                if map.get("allOf").and_then(Value::as_array) != Some(&outcome.members) {
                    self.changed = true;
                    map.insert("allOf".into(), Value::Array(outcome.members));
                }
            }
            Value::Array(items) => {
                for (i, child) in items.iter_mut().enumerate() {
                    self.visit(child, index(&at, i), false);
                }
            }
            _ => {}
        }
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
            return Member::Object;
        }
        if map.get("enum").is_some_and(Value::is_array) {
            return Member::Values(map.clone());
        }
        if let Some(all_of) = map.get("allOf").and_then(Value::as_array) {
            let folded = self.folded(map, seen).map(|outcome| outcome.members);
            return match folded.as_ref().unwrap_or(all_of).as_slice() {
                [only] => self.member(only, seen),
                many => {
                    let objects = many
                        .iter()
                        .all(|item| matches!(self.member(item, seen), Member::Object));
                    if objects {
                        Member::Object
                    } else {
                        Member::Other
                    }
                }
            };
        }
        match map.get("type") {
            Some(kind) if kind == "object" => Member::Object,
            Some(_) if map.contains_key("oneOf") || map.contains_key("anyOf") => Member::Other,
            Some(_) => Typed::of(map).map_or(Member::Other, Member::Typed),
            None if SHAPE_KEYS.iter().any(|name| map.contains_key(*name)) => {
                let object = SHAPE_KEYS
                    .iter()
                    .filter(|name| map.contains_key(**name))
                    .all(|name| OBJECT_KEYS.contains(name));
                if object {
                    Member::Object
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
        let mut members: Vec<Member> = written
            .iter()
            .map(|schema| self.member(schema, seen))
            .collect();
        members.extend(self.beside(map));
        fold_members(written, &members)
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

fn fold_members(written: &[Value], members: &[Member]) -> Option<Outcome> {
    let mut merged: Option<Typed> = None;
    for member in members {
        let Member::Typed(typed) = member else {
            continue;
        };
        merged = Some(match merged {
            None => typed.clone(),
            Some(so_far) => so_far.both(typed.clone())?,
        });
    }
    let has_values = members
        .iter()
        .any(|member| matches!(member, Member::Values(_)));
    let mut unwritten = Vec::new();
    let mut loose = Limits::default();
    for (at, member) in members.iter().enumerate() {
        let Member::Untyped(limits) = member else {
            continue;
        };
        if let Some(typed) = &mut merged {
            let limits = limits.clone().for_kind(typed.kind);
            match typed.limits.clone().tightened(limits) {
                Ok(limits) => typed.limits = limits,
                Err(name) => unwritten.push((at, vec![name])),
            }
        } else if has_values {
            match loose.clone().tightened(limits.clone()) {
                Ok(limits) => loose = limits,
                Err(name) => unwritten.push((at, vec![name])),
            }
        } else if members.iter().any(|member| matches!(member, Member::Other)) {
            let names = limits.names();
            if !names.is_empty() {
                unwritten.push((at, names));
            }
        }
    }
    if has_values {
        return fold_into_values(written, members, merged, loose, unwritten);
    }
    let keeps = |typed: &Typed| merged.as_ref() == Some(typed);
    let mut placed = false;
    let mut kept = Vec::new();
    let representative = members[..written.len()]
        .iter()
        .position(|member| matches!(member, Member::Typed(typed) if keeps(typed)));
    let documented = || {
        written
            .iter()
            .find_map(|schema| schema.get("description"))
            .cloned()
    };
    let inline = |typed: &Typed| {
        let mut schema = typed.write();
        if let Some(description) = documented() {
            schema.insert("description".into(), description);
        }
        Value::Object(schema)
    };
    for (at, schema) in written.iter().enumerate() {
        match &members[at] {
            Member::Untyped(_) => {}
            Member::Typed(_) => match (representative, &merged) {
                (Some(only), _) => {
                    if only == at {
                        kept.push(schema.clone());
                        placed = true;
                    }
                }
                (None, Some(typed)) if !placed => {
                    kept.push(inline(typed));
                    placed = true;
                }
                _ => {}
            },
            _ => kept.push(schema.clone()),
        }
    }
    if let Some(typed) = merged.as_ref().filter(|_| !placed) {
        kept.push(inline(typed));
    }
    if kept.is_empty() {
        kept.push(written[0].clone());
    }
    Some(Outcome {
        members: kept,
        unwritten,
    })
}

fn fold_into_values(
    written: &[Value],
    members: &[Member],
    merged: Option<Typed>,
    loose: Limits,
    mut unwritten: Vec<(usize, Vec<&'static str>)>,
) -> Option<Outcome> {
    let accepted = |value: &Value| match &merged {
        Some(typed) => typed.accepts(value),
        None => loose.accepts(value),
    };
    for (at, member) in members.iter().enumerate() {
        let limits = match member {
            Member::Untyped(limits) => limits,
            Member::Typed(typed) => &typed.limits,
            _ => continue,
        };
        if limits.pattern.is_some() {
            unwritten.push((at, vec!["pattern"]));
        }
    }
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
    })
}
