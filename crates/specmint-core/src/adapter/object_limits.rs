use std::collections::HashSet;
use std::rc::Rc;
use std::{mem, ptr};

use indexmap::IndexSet;
use serde_json::{Map, Value, json};

use super::all_of::{
    ANNOTATIONS, DEEPEST_COPY, Fold, MOST_COPIED, MOST_SPLIT, Shape, depth, is_nullable, nodes,
    union_of, unwritten,
};
use super::parse::keyword_types;
use super::scope::Scope;
use super::validate::{SpecNote, index, key};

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
        let known = match value {
            Value::Object(map) if scope.is_node() && !self.copying.is_empty() => {
                self.placed.get(&ptr::from_ref(map))
            }
            _ => None,
        };
        if let Some((placed, cut)) = known {
            self.cut |= cut;
            return placed.clone();
        }
        self.step();
        match value {
            Value::Object(map) => {
                let outer_cut = mem::take(&mut self.cut);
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
                let placed = Value::Object(written);
                if scope.is_node() && map.contains_key("allOf") {
                    self.placed
                        .insert(ptr::from_ref(map), (placed.clone(), self.cut));
                }
                self.cut |= outer_cut;
                placed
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
        let inner_cut = mem::take(&mut self.cut);
        self.place_limits_beside_bases(map, written, at);
        if self.cut && self.copying.is_empty() {
            self.notes.push(SpecNote::new(
                "this allOf contains itself or is too large to write out, so the generated code checks its `required` and `additionalProperties` only some levels deep",
                at.to_string(),
            ));
        }
        self.cut |= inner_cut;
    }

    fn place_limits_beside_bases(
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
        let open: Vec<Rc<Vec<&'a str>>> = others
            .iter()
            .map(|i| self.open_names(&members[*i]))
            .collect();
        let own = self.own_open_names(map, members);
        if limits.is_empty() && own.is_empty() && open.iter().all(|names| names.is_empty()) {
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
                let rules_null_out = map.contains_key("type") || is_nullable(map);
                let keeps_null = !rules_null_out && self.all_accept_null(&bases);
                let mut narrows = false;
                let mut done: HashSet<&'a str> = HashSet::new();
                let mut beside = Map::new();
                let sources = others
                    .iter()
                    .zip(&open)
                    .map(|(i, names)| (Some(*i), names.as_slice()))
                    .chain([(None, own.as_slice())]);
                for (source, names) in sources {
                    for name in names.iter().copied() {
                        if self.is_settled(map, &bases, name)
                            || !done.insert(name)
                            || require_inline(written, &mut placed, &others, name)
                        {
                            continue;
                        }
                        let declared = self.declared_by(&bases, name);
                        if let Some(schema) = declared.schema {
                            let property = self.property_copy(schema);
                            let target = match source {
                                Some(i) => inline_properties(&mut placed[i]),
                                None => written.get_mut("properties"),
                            };
                            let target = target.and_then(Value::as_object_mut);
                            target.unwrap_or(&mut beside).insert(name.into(), property);
                        } else if declared.in_union
                            && source.is_none_or(|i| !self.declared(&members[i], name).in_union)
                        {
                            let location =
                                source.map_or(at.to_string(), |i| index(&key(at, "allOf"), i));
                            self.notes.push(unwritten("required", location));
                        }
                    }
                }
                for member in limits {
                    let mut missing = Vec::new();
                    for name in self.names_required_by(&members[member]) {
                        if !self.is_settled(map, &bases, name)
                            && done.insert(name)
                            && !require_inline(written, &mut placed, &others, name)
                        {
                            missing.push(name);
                        }
                    }
                    let inline = placed[member].take();
                    let (rest, added, unplaced) =
                        self.required_member(&members[member], inline, &bases, &missing);
                    let location = index(&key(at, "allOf"), member);
                    self.notes.extend(
                        unplaced
                            .iter()
                            .map(|_| unwritten("required", location.clone())),
                    );
                    narrows |= limits_more(&rest) || added.is_some();
                    placed[member] = rest;
                    placed.extend(added);
                }
                if !beside.is_empty() {
                    narrows = true;
                    require_beside(&mut placed, beside);
                }
                if keeps_null && narrows {
                    written.insert("nullable".into(), Value::Bool(true));
                }
                self.changed |= !done.is_empty() || narrows;
            }
            Some(Shape::Values) => {
                for member in limits {
                    placed[member] = annotations(&members[member]);
                }
            }
            Some(Shape::Mixed) => {
                let narrowing: Vec<(String, &'a Value)> = limits
                    .iter()
                    .map(|i| (index(&key(at, "allOf"), *i), &members[*i]))
                    .collect();
                let notes = self.notes.len();
                let mut left = MOST_SPLIT;
                for (i, shape) in others.iter().zip(&shapes) {
                    if *shape != Shape::Mixed {
                        continue;
                    }
                    let Some(branches) =
                        self.in_object_branches(&members[*i], &narrowing, (at, &own), &mut left)
                    else {
                        self.notes.truncate(notes);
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
        limits: &[(String, &'a Value)],
        beside: (&str, &[&'a str]),
        left: &mut usize,
    ) -> Option<Value> {
        *left = left.checked_sub(1)?;
        match self.shape(schema, &mut Vec::new()) {
            Shape::Values => Some(self.placed_copy(schema)),
            Shape::Objects => {
                let mut members = vec![self.placed_copy(schema)];
                for (location, limit) in limits {
                    let mut missing = Vec::new();
                    for name in self.names_required_by(limit) {
                        if !require_inline(&mut Map::new(), &mut members, &[0], name) {
                            missing.push(name);
                        }
                    }
                    let inline = self.placed_copy(limit);
                    let (rest, added, unplaced) =
                        self.required_member(limit, inline, &[schema], &missing);
                    let note = unwritten("required", location.clone());
                    if !unplaced.is_empty() && !self.notes.contains(&note) {
                        self.notes.push(note);
                    }
                    members.extend(limits_more(&rest).then_some(rest));
                    members.extend(added);
                }
                let (at, names) = beside;
                let mut missing = Vec::new();
                for name in names.iter().copied() {
                    if !require_inline(&mut Map::new(), &mut members, &[0], name) {
                        missing.push(name);
                    }
                }
                let (properties, _, unplaced) = self.copied_properties(&[schema], &missing);
                let note = unwritten("required", at.to_string());
                if !unplaced.is_empty() && !self.notes.contains(&note) {
                    self.notes.push(note);
                }
                members.extend(required_object(properties));
                Some(match members.as_slice() {
                    [only] => only.clone(),
                    _ if self.accepts_null(schema) => json!({ "allOf": members, "nullable": true }),
                    _ => json!({ "allOf": members }),
                })
            }
            Shape::Mixed => {
                let (union, members) = self.union_under(schema)?;
                let nullable = self.accepts_null(schema)
                    && !members.iter().any(|member| self.accepts_null(member));
                let members = members
                    .iter()
                    .map(|schema| self.in_object_branches(schema, limits, beside, left))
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
        inline: Value,
        bases: &[&'a Value],
        names: &[&'a str],
    ) -> (Value, Option<Value>, Vec<&'a str>) {
        let (properties, mut undeclared, unplaced) = self.copied_properties(bases, names);
        if undeclared.len() + unplaced.len() == self.names_required_by(member).len() {
            return (inline, None, unplaced);
        }
        let mut rest = match inline {
            Value::Object(map) if map.contains_key("$ref") => self
                .target(member)
                .map(|target| self.placed_copy(target))
                .and_then(|target| target.as_object().cloned())
                .unwrap_or(map),
            Value::Object(map) => map,
            other => return (other, None, unplaced),
        };
        undeclared.extend(unplaced.iter().copied());
        rest.shift_remove("required");
        if !undeclared.is_empty() {
            rest.insert("required".into(), json!(undeclared));
        }
        let added = required_object(properties);
        if rest.keys().all(|name| is_annotation(name))
            && let Some(Value::Object(added)) = added
        {
            rest.extend(added);
            return (Value::Object(rest), None, unplaced);
        }
        (Value::Object(rest), added, unplaced)
    }

    fn copied_properties(
        &mut self,
        bases: &[&'a Value],
        names: &[&'a str],
    ) -> (Map<String, Value>, Vec<&'a str>, Vec<&'a str>) {
        let mut properties = Map::new();
        let mut undeclared = Vec::new();
        let mut unplaced = Vec::new();
        for name in names.iter().copied() {
            let declared = self.declared_by(bases, name);
            match declared.schema {
                Some(_)
                    if bases
                        .iter()
                        .any(|base| self.declared(base, name).is_settled()) => {}
                Some(schema) => {
                    properties.insert(name.into(), self.property_copy(schema));
                }
                None if declared.in_union => unplaced.push(name),
                None => undeclared.push(name),
            }
        }
        (properties, undeclared, unplaced)
    }

    fn property_copy(&mut self, schema: &'a Value) -> Value {
        let mut copy = self.placed_copy(schema);
        if let Some(map) = copy.as_object_mut() {
            map.shift_remove("description");
        }
        copy
    }

    fn is_settled(&mut self, own: &Map<String, Value>, bases: &[&'a Value], name: &'a str) -> bool {
        (declares(own, name) && requires(own, name))
            || self.is_tagged(own, bases, name)
            || bases
                .iter()
                .any(|base| self.declared(base, name).is_settled())
    }

    fn is_tagged(&mut self, own: &Map<String, Value>, bases: &[&'a Value], name: &'a str) -> bool {
        self.components.contains(&ptr::from_ref(own))
            && bases
                .iter()
                .any(|base| base.get("$ref").is_some() && self.declared(base, name).discriminates)
    }

    fn discriminates(&self, map: &'a Map<String, Value>, name: &str) -> bool {
        let property = map.get("properties").and_then(|own| own.get(name));
        let kind = property
            .and_then(|property| self.target(property))
            .and_then(|property| property.get("type"));
        map.get("discriminator")
            .and_then(|discriminator| discriminator.get("propertyName"))
            .is_some_and(|tag| tag == name)
            && kind.is_some_and(|kind| kind == "string")
            && union_of(map).is_none()
    }

    fn declared_by(&mut self, bases: &[&'a Value], name: &'a str) -> Declared<'a> {
        bases.iter().fold(Declared::default(), |found, base| {
            found.or(self.declared(base, name))
        })
    }

    fn declared(&mut self, schema: &'a Value, name: &'a str) -> Declared<'a> {
        let Some(map) = self.target(schema).and_then(Value::as_object) else {
            return Declared::default();
        };
        let this = (ptr::from_ref(map), name);
        if let Some(known) = self.declared.get(&this) {
            return *known;
        }
        self.step();
        let members = |nested: &str| {
            map.get(nested)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        };
        let mut found = Declared {
            schema: map.get("properties").and_then(|own| own.get(name)),
            required: requires(map, name),
            in_union: false,
            discriminates: self.discriminates(map, name),
        };
        self.declared.insert(this, found);
        for member in members("allOf") {
            let member_found = self.declared(member, name);
            found = found.or(Declared {
                discriminates: member_found.discriminates && member.get("$ref").is_some(),
                ..member_found
            });
        }
        let tagged = members("allOf").next().is_some()
            && found.discriminates
            && self.components.contains(&ptr::from_ref(map));
        found.required |= tagged;
        self.declared.insert(this, found);
        for member in members("oneOf").chain(members("anyOf")) {
            let member = self.declared(member, name);
            found.in_union |= member.schema.is_some() || member.in_union;
        }
        self.declared.insert(this, found);
        found
    }

    fn open_names(&mut self, schema: &'a Value) -> Rc<Vec<&'a str>> {
        let Some(map) = self.target(schema).and_then(Value::as_object) else {
            return Rc::default();
        };
        let this = ptr::from_ref(map);
        if let Some(known) = self.open.get(&this) {
            return known.clone();
        }
        self.step();
        self.open.insert(this, Rc::default());
        let of_objects = map.get("type").is_none_or(|kind| kind == "object");
        let mut names = Vec::new();
        if of_objects && !map.contains_key("enum") {
            names.extend(required_names(map));
            let members = map.get("allOf").and_then(Value::as_array);
            for member in members.into_iter().flatten() {
                names.extend(self.open_names(member).iter());
            }
        }
        let mut seen = HashSet::new();
        names.retain(|name| seen.insert(*name) && self.declared(schema, name).schema.is_none());
        let names = Rc::new(names);
        self.open.insert(this, names.clone());
        names
    }

    fn own_open_names(
        &mut self,
        map: &'a Map<String, Value>,
        members: &'a [Value],
    ) -> Vec<&'a str> {
        let members: Vec<&'a Value> = members.iter().collect();
        let mut names = Vec::new();
        for name in required_names(map) {
            let found = self.declared_by(&members, name);
            if !declares(map, name) && (found.schema.is_some() || found.in_union) {
                names.push(name);
            }
        }
        names
    }

    pub(super) fn all_accept_null(&mut self, members: &[&'a Value]) -> bool {
        let typed: Vec<&'a Value> = members
            .iter()
            .copied()
            .filter(|schema| self.limited(schema) == Limited::Other)
            .collect();
        !typed.is_empty() && typed.iter().all(|schema| self.accepts_null(schema))
    }

    fn placed_copy(&mut self, schema: &'a Value) -> Value {
        let this = ptr::from_ref(schema);
        if self.copying.contains(&this) || self.copying.len() >= DEEPEST_COPY {
            self.cut = true;
            return schema.clone();
        }
        let notes = self.notes.len();
        self.copying.push(this);
        let copy = self.place_object_limits(schema, "", Scope::Node);
        self.copying.pop();
        self.notes.truncate(notes);
        if copy != *schema && (nodes(&copy) > MOST_COPIED || depth(&copy) > DEEPEST_COPY) {
            self.cut = true;
            return schema.clone();
        }
        copy
    }

    fn names_required_by(&self, member: &'a Value) -> Vec<&'a str> {
        let mut names = IndexSet::new();
        let mut seen = HashSet::new();
        let mut pending = vec![member];
        while let Some(schema) = pending.pop() {
            let Some(map) = self.target(schema).and_then(Value::as_object) else {
                continue;
            };
            if !seen.insert(ptr::from_ref(map)) {
                continue;
            }
            let list = |name: &str| {
                map.get(name)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
            };
            names.extend(list("required").filter_map(Value::as_str));
            pending.extend(list("allOf").rev());
        }
        names.into_iter().collect()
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

#[derive(Clone, Copy, Default)]
pub(super) struct Declared<'a> {
    schema: Option<&'a Value>,
    required: bool,
    in_union: bool,
    discriminates: bool,
}

impl Declared<'_> {
    fn is_settled(self) -> bool {
        self.schema.is_some() && self.required
    }

    fn or(self, other: Self) -> Self {
        Self {
            schema: self.schema.or(other.schema),
            required: self.required || other.required,
            in_union: self.in_union || other.in_union,
            discriminates: self.discriminates || other.discriminates,
        }
    }
}

fn required_names(map: &Map<String, Value>) -> impl Iterator<Item = &str> {
    let names = map.get("required").and_then(Value::as_array);
    names.into_iter().flatten().filter_map(Value::as_str)
}

fn requires(map: &Map<String, Value>, name: &str) -> bool {
    required_names(map).any(|own| own == name)
}

fn declares(map: &Map<String, Value>, name: &str) -> bool {
    map.get("properties")
        .is_some_and(|properties| properties.get(name).is_some())
}

fn required_object(properties: Map<String, Value>) -> Option<Value> {
    (!properties.is_empty()).then(|| {
        let required: Vec<&String> = properties.keys().collect();
        json!({ "type": "object", "required": required, "properties": properties })
    })
}

fn require_beside(members: &mut Vec<Value>, properties: Map<String, Value>) {
    let typed = members
        .last_mut()
        .filter(|last| last.get("type").is_some_and(|kind| kind == "object"));
    let Some(own) = typed
        .and_then(inline_properties)
        .and_then(Value::as_object_mut)
    else {
        members.extend(required_object(properties));
        return;
    };
    let names: Vec<String> = properties.keys().cloned().collect();
    own.extend(properties);
    if let Some(last) = members.last_mut().and_then(Value::as_object_mut) {
        for name in &names {
            require(last, name);
        }
    }
}

fn inline_properties(member: &mut Value) -> Option<&mut Value> {
    let map = member.as_object_mut()?;
    let wraps_one = map.len() == 1
        && map
            .get("allOf")
            .and_then(Value::as_array)
            .is_some_and(|members| members.len() == 1);
    if wraps_one {
        return map.get_mut("allOf")?.get_mut(0).and_then(inline_properties);
    }
    let separate = ["$ref", "allOf", "oneOf", "anyOf"]
        .iter()
        .any(|name| map.contains_key(*name))
        || map
            .get("additionalProperties")
            .is_some_and(Value::is_object);
    (!separate).then(|| map.entry("properties").or_insert_with(|| json!({})))
}

fn require(schema: &mut Map<String, Value>, name: &str) {
    let required = schema.entry("required").or_insert_with(|| json!([]));
    if let Some(names) = required.as_array_mut()
        && !names.iter().any(|own| own == name)
    {
        names.push(json!(name));
    }
}

fn require_inline(
    own: &mut Map<String, Value>,
    members: &mut [Value],
    among: &[usize],
    name: &str,
) -> bool {
    let schema = if declares(own, name) {
        Some(own)
    } else {
        let at = among.iter().find(|i| {
            members[**i]
                .as_object()
                .is_some_and(|member| declares(member, name))
        });
        at.and_then(|i| members[*i].as_object_mut())
    };
    let Some(schema) = schema else {
        return false;
    };
    require(schema, name);
    true
}

fn limits_more(member: &Value) -> bool {
    member
        .as_object()
        .is_some_and(|member| member.keys().any(|name| !is_annotation(name)))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(schemas: &Value) -> (Value, Vec<SpecNote>, usize) {
        let doc = json!({ "components": { "schemas": schemas } });
        let mut fold = Fold::of(&doc);
        let mut written = fold.place_object_limits(&doc, "", Scope::Document);
        let schemas = written["components"]["schemas"].take();
        (schemas, fold.notes, fold.steps)
    }

    fn reference(name: &str, at: usize) -> Value {
        json!({ "$ref": format!("#/components/schemas/{name}{at}") })
    }

    fn object() -> Value {
        json!({ "type": "object", "properties": { "a": { "type": "string" } } })
    }

    fn doubled_refs(depth: usize) -> Value {
        let mut schemas = Map::new();
        for at in 0..depth {
            let next = reference("R", at + 1);
            schemas.insert(format!("R{at}"), json!({ "allOf": [next, next] }));
        }
        schemas.insert(format!("R{depth}"), json!({ "required": ["a"] }));
        schemas.insert(
            "Top".into(),
            json!({ "allOf": [object(), reference("R", 0)] }),
        );
        Value::Object(schemas)
    }

    fn nested_extras(depth: usize) -> Value {
        let schema = (0..depth).fold(
            json!({ "type": "string" }),
            |inner, _| json!({ "allOf": [object(), { "additionalProperties": inner }] }),
        );
        json!({ "Top": schema })
    }

    fn nested_branches(depth: usize) -> Value {
        let schema = (0..depth).fold(json!({ "type": "string" }), |inner, _| {
            json!({ "allOf": [
                { "oneOf": [
                    { "type": "string" },
                    { "type": "object", "properties": { "a": inner } },
                ] },
                { "required": ["a"] },
            ] })
        });
        json!({ "Top": schema })
    }

    fn required_again(depth: usize) -> Value {
        let mut schemas = Map::new();
        schemas.insert("R0".into(), object());
        for at in 1..=depth {
            let below = reference("R", at - 1);
            let typed = json!({ "type": "object", "required": ["a", "z"] });
            schemas.insert(
                format!("R{at}"),
                json!({ "allOf": [below, below, typed], "required": ["a"] }),
            );
        }
        Value::Object(schemas)
    }

    fn doubled_properties(depth: usize) -> Value {
        doubled(
            depth,
            |below| json!({ "allOf": [below, { "required": ["a", "b"] }] }),
        )
    }

    fn doubled_properties_beside(depth: usize) -> Value {
        doubled(
            depth,
            |below| json!({ "allOf": [below], "required": ["a", "b"] }),
        )
    }

    fn doubled(depth: usize, limited: fn(Value) -> Value) -> Value {
        let mut schemas = Map::new();
        for at in 0..depth {
            let next = limited(reference("O", at + 1));
            schemas.insert(
                format!("O{at}"),
                json!({ "type": "object", "properties": { "a": next, "b": next } }),
            );
        }
        let text = json!({ "type": "string" });
        schemas.insert(
            format!("O{depth}"),
            json!({ "type": "object", "properties": { "a": text, "b": text } }),
        );
        Value::Object(schemas)
    }

    #[test]
    fn placing_stays_in_proportion_to_the_depth() {
        for (shape, build) in [
            ("refs", doubled_refs as fn(usize) -> Value),
            ("additionalProperties", nested_extras),
            ("union branches", nested_branches),
            ("required properties", doubled_properties),
            ("names required again", required_again),
            ("properties beside", doubled_properties_beside),
        ] {
            let (_, _, half) = placed(&build(16));
            let (written, _, steps) = placed(&build(32));
            assert!(steps <= half * 5, "{shape}: {half} steps, then {steps}");
            assert!(nodes(&written) < 1_000_000, "{shape}");
        }
    }

    #[test]
    fn a_name_required_through_several_paths_is_placed_once() {
        let (written, notes, _) = placed(&doubled_refs(200));
        assert_eq!(notes, []);
        assert_eq!(written["Top"]["allOf"][0]["required"], json!(["a"]));
    }

    #[test]
    fn a_required_property_that_leads_back_to_its_all_of_is_placed_some_levels_deep() {
        let node = json!({ "$ref": "#/components/schemas/Node" });
        let (written, notes, _) = placed(&json!({
            "Node": { "type": "object", "properties": {
                "next": { "allOf": [node, { "required": ["next"] }] },
            } },
        }));
        let next = &written["Node"]["properties"]["next"];
        assert_eq!(next["allOf"][0], node);
        assert_eq!(next["allOf"][1]["required"], json!(["next"]));
        assert_eq!(notes.len(), 1, "{notes:#?}");
        assert_eq!(notes[0].location, "components.schemas.Node.properties.next");
        assert!(notes[0].message.contains("contains itself"));
    }

    #[test]
    fn a_name_required_again_along_a_chain_is_written_once() {
        let (written, notes, _) = placed(&required_again(100));
        assert_eq!(notes, []);
        let typed = |at: usize| written[format!("R{at}")]["allOf"][2].clone();
        assert_eq!(typed(1)["properties"], json!({ "a": { "type": "string" } }));
        assert_eq!(
            typed(100),
            json!({ "type": "object", "required": ["a", "z"] })
        );
    }

    #[test]
    fn a_property_whose_all_of_requires_itself_is_placed_some_levels_deep() {
        let node = json!({ "$ref": "#/components/schemas/Node" });
        for next in [
            json!({ "allOf": [node], "required": ["next"] }),
            json!({ "allOf": [node, { "type": "object", "required": ["next"] }] }),
        ] {
            let (written, notes, _) = placed(&json!({
                "Node": { "type": "object", "properties": { "next": next } },
            }));
            let next = &written["Node"]["properties"]["next"]["allOf"];
            assert_eq!(next[0], node);
            assert!(next[1]["properties"]["next"].is_object(), "{next}");
            assert_eq!(notes.len(), 1, "{notes:#?}");
            assert!(notes[0].message.contains("contains itself"));
        }
    }
}
