use std::collections::HashSet;
use std::ptr;

use serde_json::{Map, Value, json};

use super::all_of::{ANNOTATIONS, Fold, MOST_SPLIT, Shape, union_of, unwritten};
use super::parse::keyword_types;
use super::scope::Scope;
use super::validate::{index, key};

const OBJECT_LIMITS: [&str; 7] = [
    "required",
    "additionalProperties",
    "patternProperties",
    "propertyNames",
    "minProperties",
    "maxProperties",
    "unevaluatedProperties",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Limited {
    ObjectsOnly,
    Nothing,
    Other,
}

impl<'a> Fold<'a> {
    pub(super) fn place_object_limits(
        &mut self,
        value: &'a Value,
        at: &str,
        scope: Scope<'_>,
    ) -> Value {
        if !scope.reaches_schemas() {
            return value.clone();
        }
        self.step();
        match value {
            Value::Object(map) => {
                let mut written: Map<String, Value> = map
                    .iter()
                    .map(|(name, child)| {
                        let placed = self.place_object_limits(
                            child,
                            &key(at, name),
                            scope.field(name, child),
                        );
                        (name.clone(), placed)
                    })
                    .collect();
                if scope.is_node() {
                    self.drop_keywords_of_other_types(&mut written);
                    self.place_limits_of_members(map, &mut written, at);
                }
                Value::Object(written)
            }
            Value::Array(items) => items
                .iter()
                .enumerate()
                .map(|(i, child)| self.place_object_limits(child, &index(at, i), scope.entry()))
                .collect(),
            _ => value.clone(),
        }
    }

    fn drop_keywords_of_other_types(&mut self, written: &mut Map<String, Value>) {
        const TYPES: [&str; 6] = ["string", "number", "integer", "boolean", "array", "object"];
        let Some(own) = written.get("type").and_then(Value::as_str) else {
            return;
        };
        if !TYPES.contains(&own) {
            return;
        }
        let other: Vec<String> = written
            .iter()
            .filter(|(name, value)| {
                let types = keyword_types(name, value);
                *name != "format" && !types.is_empty() && !types.contains(&own)
            })
            .map(|(name, _)| name.clone())
            .collect();
        for name in other {
            written.shift_remove(&name);
            self.changed = true;
        }
    }

    fn place_limits_of_members(
        &mut self,
        map: &'a Map<String, Value>,
        written: &mut Map<String, Value>,
        at: &str,
    ) {
        let Some(members) = map.get("allOf").and_then(Value::as_array) else {
            return;
        };
        if map.contains_key("enum") {
            return;
        }
        let (limits, others): (Vec<usize>, Vec<usize>) =
            (0..members.len()).partition(|i| self.limited(&members[*i]) == Limited::ObjectsOnly);
        if limits.is_empty() {
            return;
        }
        let beside = match map.get("type").and_then(Value::as_str) {
            Some("object") => Some(Shape::Objects),
            Some(_) => Some(Shape::Values),
            None => map.contains_key("properties").then_some(Shape::Objects),
        };
        let shapes: Vec<Shape> = others
            .iter()
            .map(|i| self.shape(&members[*i], &mut Vec::new()))
            .chain(beside)
            .collect();
        let shape = [Shape::Objects, Shape::Values, Shape::Mixed]
            .into_iter()
            .find(|shape| shapes.contains(shape));
        let Some(Value::Array(mut placed)) = written.get("allOf").cloned() else {
            return;
        };
        match shape {
            Some(Shape::Objects) => {
                let bases: Vec<&'a Value> = others.iter().map(|i| &members[*i]).collect();
                for member in limits {
                    let mut missing = Vec::new();
                    for name in self.names_required_by(&members[member]) {
                        if !require_inline(written, &mut placed, &others, &name) {
                            missing.push(name);
                        }
                    }
                    let (rest, added, unplaced) =
                        self.required_member(&members[member], &bases, &missing);
                    let location = index(&key(at, "allOf"), member);
                    self.notes.extend(
                        unplaced
                            .iter()
                            .map(|_| unwritten("required", location.clone())),
                    );
                    placed[member] = rest;
                    placed.extend(added);
                }
            }
            Some(Shape::Values) => {
                for member in limits {
                    placed[member] = annotations(&members[member]);
                }
            }
            Some(Shape::Mixed) => {
                let members_placed: Vec<&'a Value> = limits.iter().map(|i| &members[*i]).collect();
                let mut left = MOST_SPLIT;
                for (i, shape) in others.iter().zip(&shapes) {
                    if *shape != Shape::Mixed {
                        continue;
                    }
                    let Some(branches) =
                        self.in_object_branches(&members[*i], &members_placed, &mut left)
                    else {
                        return;
                    };
                    placed[*i] = branches;
                }
                for member in limits {
                    placed[member] = annotations(&members[member]);
                }
            }
            _ => return,
        }
        if written.get("allOf").and_then(Value::as_array) != Some(&placed) {
            written.insert("allOf".into(), Value::Array(placed));
            self.changed = true;
        }
    }

    fn in_object_branches(
        &mut self,
        schema: &'a Value,
        limits: &[&'a Value],
        left: &mut usize,
    ) -> Option<Value> {
        *left = left.checked_sub(1)?;
        match self.shape(schema, &mut Vec::new()) {
            Shape::Values => Some(self.placed_copy(schema)),
            Shape::Objects => {
                let mut members = vec![self.placed_copy(schema)];
                for limit in limits {
                    let mut missing = Vec::new();
                    for name in self.names_required_by(limit) {
                        if !require_inline(&mut Map::new(), &mut members, &[0], &name) {
                            missing.push(name);
                        }
                    }
                    let (rest, added, _) = self.required_member(limit, &[schema], &missing);
                    let limits_more = rest
                        .as_object()
                        .is_some_and(|rest| rest.keys().any(|name| !is_annotation(name)));
                    members.extend(limits_more.then_some(rest));
                    members.extend(added);
                }
                Some(match members.as_slice() {
                    [only] => only.clone(),
                    _ => json!({ "allOf": members }),
                })
            }
            Shape::Mixed => {
                let nullable = self.accepts_null(schema);
                let (union, members) = self.union_under(schema)?;
                let members = members
                    .iter()
                    .map(|schema| self.in_object_branches(schema, limits, left))
                    .collect::<Option<Vec<Value>>>()?;
                let mut placed = Map::from_iter([(union.to_string(), Value::Array(members))]);
                if nullable {
                    placed.insert("nullable".into(), Value::Bool(true));
                }
                Some(Value::Object(placed))
            }
            Shape::Unknown => None,
        }
    }

    fn required_member(
        &mut self,
        member: &'a Value,
        bases: &[&'a Value],
        names: &[String],
    ) -> (Value, Option<Value>, Vec<String>) {
        let mut properties = Map::new();
        let mut undeclared = Vec::new();
        let mut unplaced = Vec::new();
        for name in names {
            let found = Declared::of(self, bases, name);
            match found.schema {
                Some(_) if found.required => {}
                Some(schema) => {
                    let mut schema = self.placed_copy(schema);
                    if let Some(map) = schema.as_object_mut() {
                        map.shift_remove("description");
                    }
                    properties.insert(name.clone(), schema);
                }
                None if found.in_union => unplaced.push(name.clone()),
                None => undeclared.push(name.clone()),
            }
        }
        let mut rest = match self.placed_copy(member) {
            Value::Object(map) if map.contains_key("$ref") => self
                .target(member)
                .map(|target| self.placed_copy(target))
                .and_then(|target| target.as_object().cloned())
                .unwrap_or(map),
            Value::Object(map) => map,
            other => return (other, None, unplaced),
        };
        if rest.contains_key("allOf") || rest.contains_key("oneOf") || rest.contains_key("anyOf") {
            rest = self
                .placed_copy(member)
                .as_object()
                .cloned()
                .unwrap_or_default();
        } else {
            undeclared.extend(unplaced.iter().cloned());
            rest.shift_remove("required");
            if !undeclared.is_empty() {
                rest.insert("required".into(), json!(undeclared));
            }
        }
        let added = (!properties.is_empty()).then(|| {
            let required: Vec<&String> = properties.keys().collect();
            json!({ "type": "object", "required": required, "properties": properties })
        });
        if rest.keys().all(|name| is_annotation(name))
            && let Some(Value::Object(added)) = added
        {
            rest.extend(added);
            return (Value::Object(rest), None, unplaced);
        }
        (Value::Object(rest), added, unplaced)
    }

    fn placed_copy(&mut self, schema: &'a Value) -> Value {
        let notes = self.notes.len();
        let copy = self.place_object_limits(schema, "", Scope::Node);
        self.notes.truncate(notes);
        copy
    }

    fn names_required_by(&self, member: &'a Value) -> Vec<String> {
        let Some(map) = self.target(member).and_then(Value::as_object) else {
            return Vec::new();
        };
        let list = |name: &str| map.get(name).and_then(Value::as_array);
        let mut names: Vec<String> = list("required")
            .into_iter()
            .flatten()
            .filter_map(|name| name.as_str().map(str::to_string))
            .collect();
        for nested in list("allOf").into_iter().flatten() {
            names.extend(self.names_required_by(nested));
        }
        names
    }

    pub(super) fn limited(&mut self, schema: &'a Value) -> Limited {
        let Some(map) = self.target(schema).and_then(Value::as_object) else {
            return Limited::Other;
        };
        let this = ptr::from_ref(map);
        if let Some(known) = self.limited.get(&this) {
            return *known;
        }
        self.step();
        self.limited.insert(this, Limited::Other);
        let nested = ["allOf", "oneOf", "anyOf"];
        let own = map.keys().all(|name| {
            is_annotation(name)
                || name == "nullable"
                || OBJECT_LIMITS.contains(&name.as_str())
                || nested.contains(&name.as_str())
        });
        let mut found = match own {
            false => Limited::Other,
            true if OBJECT_LIMITS.iter().any(|name| map.contains_key(*name)) => {
                Limited::ObjectsOnly
            }
            true => Limited::Nothing,
        };
        for member in nested
            .iter()
            .filter_map(|name| map.get(*name)?.as_array())
            .flatten()
        {
            if found == Limited::Other {
                break;
            }
            match self.limited(member) {
                Limited::Nothing => {}
                limited => found = limited,
            }
        }
        self.limited.insert(this, found);
        found
    }

    pub(super) fn union_under(
        &mut self,
        schema: &'a Value,
    ) -> Option<(&'static str, &'a Vec<Value>)> {
        let map = self.target(schema)?.as_object()?;
        let Some(members) = map.get("allOf").and_then(Value::as_array) else {
            return union_of(map);
        };
        let mixed = members
            .iter()
            .find(|schema| self.shape(schema, &mut Vec::new()) == Shape::Mixed)?;
        self.union_under(mixed)
    }
}

struct Declared<'a> {
    schema: Option<&'a Value>,
    required: bool,
    in_union: bool,
}

impl<'a> Declared<'a> {
    fn of(fold: &Fold<'a>, bases: &[&'a Value], name: &str) -> Self {
        let mut declared = Self {
            schema: None,
            required: false,
            in_union: false,
        };
        let mut seen = HashSet::new();
        let mut pending: Vec<(&'a Value, bool)> =
            bases.iter().rev().map(|base| (*base, false)).collect();
        while let Some((schema, in_union)) = pending.pop() {
            let Some(map) = fold.target(schema).and_then(Value::as_object) else {
                continue;
            };
            if !seen.insert((ptr::from_ref(map), in_union)) {
                continue;
            }
            let own = map
                .get("properties")
                .and_then(|properties| properties.get(name));
            if in_union {
                declared.in_union |= own.is_some();
            } else {
                declared.schema = declared.schema.or(own);
                declared.required |= map
                    .get("required")
                    .and_then(Value::as_array)
                    .is_some_and(|names| names.iter().any(|own| own == name));
            }
            for (nested, is_union) in [("allOf", false), ("oneOf", true), ("anyOf", true)] {
                let members = map.get(nested).and_then(Value::as_array);
                pending.extend(
                    members
                        .into_iter()
                        .flatten()
                        .rev()
                        .map(|member| (member, in_union || is_union)),
                );
            }
        }
        declared
    }
}

fn require_inline(
    own: &mut Map<String, Value>,
    members: &mut [Value],
    among: &[usize],
    name: &str,
) -> bool {
    let declares = |schema: &Map<String, Value>| {
        schema
            .get("properties")
            .is_some_and(|properties| properties.get(name).is_some())
    };
    let schema = if declares(own) {
        Some(own)
    } else {
        let at = among
            .iter()
            .find(|i| members[**i].as_object().is_some_and(declares));
        at.and_then(|i| members[*i].as_object_mut())
    };
    let Some(schema) = schema else {
        return false;
    };
    let required = schema.entry("required").or_insert_with(|| json!([]));
    if let Some(names) = required.as_array_mut()
        && !names.iter().any(|own| own == name)
    {
        names.push(json!(name));
    }
    true
}

fn is_annotation(name: &str) -> bool {
    ANNOTATIONS.contains(&name) || name.starts_with("x-")
}

fn annotations(member: &Value) -> Value {
    member
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, _)| is_annotation(name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect::<Map<String, Value>>()
        .into()
}
