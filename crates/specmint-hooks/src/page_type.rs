use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;

use serde_json::Value;

use specmint::adapter::EnumValue;
use specmint_plugin_ts::{
    EnumMember, ObjectField, ObjectType, SchemaTypeNames, TaggedType, TsType,
};

const SAFE_INTEGER: u64 = 1 << 53;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Counter {
    Number,
    Bigint,
}

impl Counter {
    pub fn literal(self, number: &serde_json::Number) -> String {
        match self {
            Self::Number => number.to_string(),
            Self::Bigint => bigint_literal(number),
        }
    }
}

fn bigint_literal(number: &serde_json::Number) -> String {
    let safe = number.as_u64().is_some_and(|value| value <= SAFE_INTEGER)
        || number
            .as_i64()
            .is_some_and(|value| value.unsigned_abs() <= SAFE_INTEGER);
    if safe {
        format!("BigInt({number})")
    } else {
        format!("BigInt('{number}')")
    }
}

fn keyword_of(value: &EnumValue) -> &'static str {
    match value {
        EnumValue::String(_) => "string",
        EnumValue::Number(_) => "number",
        EnumValue::Bool(_) => "boolean",
        EnumValue::Null => "null",
    }
}

fn is_canonical_index(segment: &str) -> bool {
    segment
        .parse::<u32>()
        .is_ok_and(|index| index.to_string() == segment)
}

fn distinct(types: impl IntoIterator<Item = TsType>) -> Vec<TsType> {
    let mut kept: Vec<TsType> = Vec::new();
    for ty in types {
        if !kept.contains(&ty) {
            kept.push(ty);
        }
    }
    kept
}

fn union(types: Vec<TsType>) -> TsType {
    let mut types = distinct(types.into_iter().flat_map(|ty| match ty {
        TsType::Union(types) => types,
        other => vec![other],
    }));
    if types.len() == 1 {
        types.remove(0)
    } else {
        TsType::Union(types)
    }
}

fn intersection(types: Vec<TsType>) -> Option<TsType> {
    let mut types = distinct(types.into_iter().flat_map(|ty| match ty {
        TsType::Intersection(parts) => parts.into_iter().map(|(ty, _)| ty).collect(),
        other => vec![other],
    }));
    match types.len() {
        0 | 1 => types.pop(),
        _ => Some(TsType::Intersection(
            types.into_iter().map(|ty| (ty, false)).collect(),
        )),
    }
}

struct Settled<K> {
    known: HashSet<K>,
    asked: HashSet<K>,
    changed: bool,
}

impl<K: Eq + Hash + Clone> Settled<K> {
    fn until_stable(mut pass: impl FnMut(&mut Self) -> bool) -> bool {
        let mut settled = Self {
            known: HashSet::new(),
            asked: HashSet::new(),
            changed: false,
        };
        loop {
            settled.asked.clear();
            settled.changed = false;
            let found = pass(&mut settled);
            if !settled.changed {
                return found;
            }
        }
    }

    fn holds(&mut self, key: K, find: impl FnOnce(&mut Self) -> bool) -> bool {
        if self.known.contains(&key) {
            return true;
        }
        if !self.asked.insert(key.clone()) {
            return false;
        }
        let found = find(self);
        if found && self.known.insert(key) {
            self.changed = true;
        }
        found
    }
}

type Leaves = HashMap<(String, usize), Option<TsType>>;
type Pairs = Settled<(String, String, bool)>;

fn tag_object(tagged: &TaggedType) -> TsType {
    TsType::Object(Box::new(ObjectType {
        fields: vec![ObjectField {
            name: tagged.property.clone(),
            key: tagged.key.clone(),
            optional: false,
            ty: tagged.tag.clone(),
            description: None,
        }],
        index: None,
        interface: false,
    }))
}

pub(crate) struct Types<'s> {
    pub names: SchemaTypeNames<'s>,
    declarations: RefCell<HashMap<String, Rc<TsType>>>,
    steps: Cell<usize>,
}

impl<'s> Types<'s> {
    pub fn new(names: SchemaTypeNames<'s>) -> Self {
        Self {
            names,
            declarations: RefCell::default(),
            steps: Cell::new(0),
        }
    }

    fn declared(&self, target: &str) -> Rc<TsType> {
        self.steps.set(self.steps.get() + 1);
        if let Some(declared) = self.declarations.borrow().get(target) {
            return declared.clone();
        }
        let declared = Rc::new(
            self.names
                .declaration_of(target)
                .ok()
                .flatten()
                .unwrap_or(TsType::Keyword("unknown")),
        );
        self.declarations
            .borrow_mut()
            .insert(target.to_string(), declared.clone());
        declared
    }

    fn any_of(
        &self,
        ty: &TsType,
        seen: &mut HashSet<String>,
        test: &dyn Fn(&TsType) -> bool,
    ) -> bool {
        if test(ty) {
            return true;
        }
        match ty {
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.any_of(inner, seen, test)
            }
            TsType::Reference { target, .. } => {
                seen.insert(target.clone()) && self.any_of(&self.declared(target), seen, test)
            }
            TsType::Union(types) => types.iter().any(|ty| self.any_of(ty, seen, test)),
            TsType::Intersection(parts) => parts.iter().any(|(ty, _)| self.any_of(ty, seen, test)),
            TsType::Tagged(tagged) => self.any_of(&tagged.base, seen, test),
            _ => false,
        }
    }

    pub fn is_any(&self, ty: &TsType) -> bool {
        self.any_of(ty, &mut HashSet::new(), &|ty| {
            matches!(ty, TsType::Keyword("any"))
        })
    }

    pub fn holds_null(&self, ty: &TsType) -> bool {
        self.accepts(&Value::Null, ty)
    }

    fn every(&self, ty: &TsType, test: &dyn Fn(&TsType) -> bool) -> bool {
        Settled::until_stable(|settled| self.every_in(ty, settled, test))
    }

    fn every_in(
        &self,
        ty: &TsType,
        settled: &mut Settled<String>,
        test: &dyn Fn(&TsType) -> bool,
    ) -> bool {
        match ty {
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.every_in(inner, settled, test)
            }
            TsType::Reference { target, .. } => settled.holds(target.clone(), |settled| {
                self.every_in(&self.declared(target), settled, test)
            }),
            TsType::Union(types) => types
                .iter()
                .filter(|ty| !matches!(ty, TsType::Keyword("null" | "undefined")))
                .all(|ty| self.every_in(ty, settled, test)),
            TsType::Intersection(parts) => {
                parts.iter().any(|(ty, _)| self.every_in(ty, settled, test))
            }
            _ => test(ty),
        }
    }

    pub fn counter(&self, ty: &TsType) -> Option<Counter> {
        if self.every(ty, &|ty| matches!(ty, TsType::Keyword("number" | "any"))) {
            Some(Counter::Number)
        } else if self.every(ty, &|ty| matches!(ty, TsType::Keyword("bigint"))) {
            Some(Counter::Bigint)
        } else {
            None
        }
    }

    pub fn fits_no_json(&self, ty: &TsType) -> bool {
        self.every(ty, &|ty| matches!(ty, TsType::Keyword("Date" | "Blob")))
    }

    pub fn is_list(&self, ty: &TsType) -> bool {
        self.every(ty, &|ty| {
            matches!(
                ty,
                TsType::Array { .. } | TsType::Keyword("any" | "unknown" | "null" | "undefined")
            )
        })
    }

    pub fn describe(&self, ty: &TsType) -> &'static str {
        self.describe_at(ty, &mut HashMap::new())
    }

    fn describe_at(
        &self,
        ty: &TsType,
        described: &mut HashMap<String, &'static str>,
    ) -> &'static str {
        match ty {
            TsType::Keyword("string") => "a string",
            TsType::Keyword("number") => "a number",
            TsType::Keyword("boolean") => "a boolean",
            TsType::Keyword("bigint") => "a bigint",
            TsType::Keyword("Date") => "a Date",
            TsType::Keyword("Blob") => "a Blob",
            TsType::Keyword("null") => "null",
            TsType::Keyword(_) => "of an unknown type",
            TsType::Literal(_) | TsType::Member(_) => "an enum",
            TsType::Array { .. } => "an array",
            TsType::Record(_) | TsType::Object(_) | TsType::Tagged(_) => "an object",
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.describe_at(inner, described)
            }
            TsType::Reference { target, .. } => {
                if let Some(words) = described.get(target) {
                    return words;
                }
                described.insert(target.clone(), "of an unknown type");
                let words = self.describe_at(&self.declared(target), described);
                described.insert(target.clone(), words);
                words
            }
            TsType::Union(types) => {
                let mut words: Vec<&str> = types
                    .iter()
                    .filter(|ty| !matches!(ty, TsType::Keyword("null")))
                    .map(|ty| self.describe_at(ty, described))
                    .collect();
                words.dedup();
                match words.as_slice() {
                    [] => "null",
                    [only] => only,
                    _ => "a union",
                }
            }
            TsType::Intersection(parts) => {
                let mut words: Vec<&str> = parts
                    .iter()
                    .filter(|(ty, _)| !matches!(ty, TsType::Keyword("unknown")))
                    .map(|(ty, _)| self.describe_at(ty, described))
                    .collect();
                words.dedup();
                match words.as_slice() {
                    [only] => only,
                    _ => "an intersection",
                }
            }
        }
    }

    pub fn fits(&self, source: &TsType, target: &TsType) -> bool {
        !Settled::until_stable(|differ| !self.assignable(source, target, false, differ))
    }

    fn assignable(
        &self,
        source: &TsType,
        target: &TsType,
        nested: bool,
        differ: &mut Pairs,
    ) -> bool {
        if matches!(target, TsType::Keyword("unknown"))
            || matches!(source, TsType::Keyword("never"))
            || self.is_any(source)
            || self.is_any(target)
        {
            return true;
        }
        match source {
            TsType::Union(types) => {
                return types
                    .iter()
                    .all(|ty| self.assignable(ty, target, nested, differ));
            }
            TsType::Nullable(inner) => {
                return (!nested || self.holds_null(target))
                    && self.assignable(inner, target, nested, differ);
            }
            TsType::Keyword("null" | "undefined") => return !nested || self.holds_null(target),
            TsType::Declared { ty, .. } => return self.assignable(ty, target, nested, differ),
            TsType::Reference { target: name, .. } => {
                if self.names_reference(target, name) {
                    return true;
                }
                let key = (name.clone(), format!("{target:?}"), nested);
                return !differ.holds(key, |differ| {
                    !self.assignable(&self.declared(name), target, nested, differ)
                });
            }
            TsType::Intersection(parts) => {
                let mut known = parts
                    .iter()
                    .map(|(ty, _)| ty)
                    .filter(|ty| !matches!(ty, TsType::Keyword("unknown")));
                if let (Some(only), None) = (known.next(), known.next()) {
                    return self.assignable(only, target, nested, differ);
                }
            }
            _ => {}
        }
        match target {
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.assignable(source, inner, nested, differ)
            }
            TsType::Reference { target: name, .. } => {
                let key = (format!("{source:?}"), name.clone(), nested);
                !differ.holds(key, |differ| {
                    !self.assignable(source, &self.declared(name), nested, differ)
                })
            }
            TsType::Intersection(parts) => parts
                .iter()
                .all(|(ty, _)| self.assignable(source, ty, nested, differ)),
            TsType::Tagged(tagged) => {
                self.assignable(source, &tagged.base, nested, differ)
                    && self.assignable(source, &tag_object(tagged), nested, differ)
            }
            TsType::Union(types) => {
                let both = |value: bool| {
                    types
                        .iter()
                        .any(|ty| self.holds_literal(ty, &EnumValue::Bool(value)))
                };
                (matches!(source, TsType::Keyword("boolean")) && both(true) && both(false))
                    || types
                        .iter()
                        .any(|ty| self.assignable(source, ty, nested, differ))
            }
            _ => self.plain(source, target, nested, differ),
        }
    }

    fn plain(&self, source: &TsType, target: &TsType, nested: bool, differ: &mut Pairs) -> bool {
        match (source, target) {
            (TsType::Intersection(parts), _) => {
                if let (TsType::Object(wanted), Some(merged)) = (target, self.merged(parts)) {
                    return self.objects(&merged, wanted, differ);
                }
                parts
                    .iter()
                    .any(|(ty, _)| self.assignable(ty, target, nested, differ))
            }
            (TsType::Tagged(tagged), _) => {
                self.assignable(&tagged.base, target, nested, differ)
                    || self.assignable(&tag_object(tagged), target, nested, differ)
            }
            (TsType::Keyword(left), TsType::Keyword(right)) => left == right,
            (TsType::Keyword("number"), TsType::Member(member)) => {
                matches!(member.value, EnumValue::Number(_))
            }
            (TsType::Literal(left), TsType::Literal(right)) => left == right,
            (TsType::Literal(value), TsType::Keyword(keyword)) => keyword_of(value) == *keyword,
            (TsType::Literal(value @ EnumValue::Number(_)), TsType::Member(member)) => {
                &member.value == value
            }
            (TsType::Member(member), TsType::Literal(value @ EnumValue::Number(_))) => {
                &member.value == value
            }
            (TsType::Member(left), TsType::Member(right)) => {
                left.type_name == right.type_name && left.value == right.value
            }
            (TsType::Member(member), TsType::Keyword(keyword)) => {
                keyword_of(&member.value) == *keyword
            }
            (TsType::Array { items: left, .. }, TsType::Array { items: right, .. }) => {
                self.assignable(left, right, true, differ)
            }
            (TsType::Record(left), TsType::Record(right)) => {
                self.assignable(left, right, true, differ)
            }
            (TsType::Record(value), TsType::Object(object)) => {
                object
                    .fields
                    .iter()
                    .all(|field| field.optional && self.assignable(value, &field.ty, true, differ))
                    && object
                        .index
                        .as_ref()
                        .is_none_or(|index| self.assignable(value, index, true, differ))
            }
            (TsType::Object(object), TsType::Record(value)) => {
                !object.interface
                    && object
                        .fields
                        .iter()
                        .all(|field| self.assignable(&field.ty, value, true, differ))
                    && object
                        .index
                        .as_ref()
                        .is_none_or(|index| self.assignable(index, value, true, differ))
            }
            (TsType::Object(own), TsType::Object(wanted)) => self.objects(own, wanted, differ),
            _ => false,
        }
    }

    fn objects(&self, own: &ObjectType, wanted: &ObjectType, differ: &mut Pairs) -> bool {
        wanted.fields.iter().all(|field| {
            match own.fields.iter().find(|other| other.name == field.name) {
                Some(other) => {
                    (field.optional || !other.optional)
                        && self.assignable(&other.ty, &field.ty, true, differ)
                }
                None => field.optional,
            }
        }) && wanted.index.as_ref().is_none_or(|index| {
            !own.interface
                && own
                    .fields
                    .iter()
                    .all(|field| self.assignable(&field.ty, index, true, differ))
                && own
                    .index
                    .as_ref()
                    .is_none_or(|own| self.assignable(own, index, true, differ))
        })
    }

    fn merged(&self, parts: &[(TsType, bool)]) -> Option<ObjectType> {
        let mut merged = ObjectType {
            fields: Vec::new(),
            index: None,
            interface: false,
        };
        for (part, _) in parts {
            let part = match part {
                TsType::Reference { target, .. } => self.declared(target).as_ref().clone(),
                other => other.clone(),
            };
            let TsType::Object(object) = part else {
                return None;
            };
            for field in object.fields {
                match merged.fields.iter_mut().find(|own| own.name == field.name) {
                    Some(own) => own.optional &= field.optional,
                    None => merged.fields.push(field),
                }
            }
        }
        Some(merged)
    }

    fn names_reference(&self, ty: &TsType, name: &str) -> bool {
        match ty {
            TsType::Reference { target, .. } => target == name,
            TsType::Nullable(inner) => self.names_reference(inner, name),
            TsType::Union(types) => types.iter().any(|ty| self.names_reference(ty, name)),
            _ => false,
        }
    }

    fn holds_literal(&self, ty: &TsType, value: &EnumValue) -> bool {
        self.any_of(
            ty,
            &mut HashSet::new(),
            &|ty| matches!(ty, TsType::Literal(other) if other == value),
        )
    }

    pub fn accepts(&self, value: &Value, target: &TsType) -> bool {
        self.is_any(target)
            || Settled::until_stable(|settled| self.accepts_at(value, target, settled))
    }

    fn accepts_at(
        &self,
        value: &Value,
        target: &TsType,
        settled: &mut Settled<(*const Value, String)>,
    ) -> bool {
        match target {
            TsType::Keyword(keyword) => match *keyword {
                "any" | "unknown" => true,
                "null" => value.is_null(),
                "string" => value.is_string(),
                "number" => value.is_number(),
                "boolean" => value.is_boolean(),
                _ => false,
            },
            TsType::Nullable(inner) => value.is_null() || self.accepts_at(value, inner, settled),
            TsType::Declared { ty, .. } => self.accepts_at(value, ty, settled),
            TsType::Reference { target, .. } => settled
                .holds((std::ptr::from_ref(value), target.clone()), |settled| {
                    self.accepts_at(value, &self.declared(target), settled)
                }),
            TsType::Union(types) => types.iter().any(|ty| self.accepts_at(value, ty, settled)),
            TsType::Intersection(parts) => parts
                .iter()
                .all(|(ty, _)| self.accepts_at(value, ty, settled)),
            TsType::Tagged(tagged) => self.accepts_at(value, &tagged.base, settled),
            TsType::Literal(expected) => expected.matches(value),
            TsType::Member(member) => value.is_number() && member.value.matches(value),
            TsType::Array { items, .. } => value.as_array().is_some_and(|values| {
                values
                    .iter()
                    .all(|value| self.accepts_at(value, items, settled))
            }),
            TsType::Record(item) => value.as_object().is_some_and(|entries| {
                entries
                    .values()
                    .all(|value| self.accepts_at(value, item, settled))
            }),
            TsType::Object(object) => value.as_object().is_some_and(|entries| {
                object
                    .fields
                    .iter()
                    .all(|field| field.optional || entries.contains_key(&field.name))
                    && entries.iter().all(|(name, value)| {
                        match object.fields.iter().find(|field| &field.name == name) {
                            Some(field) => self.accepts_at(value, &field.ty, settled),
                            None => object
                                .index
                                .as_ref()
                                .is_some_and(|index| self.accepts_at(value, index, settled)),
                        }
                    })
            }),
        }
    }

    pub fn member(&self, value: &Value, target: &TsType) -> Option<EnumMember> {
        self.member_at(value, target, &mut HashSet::new())
    }

    fn member_at(
        &self,
        value: &Value,
        target: &TsType,
        seen: &mut HashSet<String>,
    ) -> Option<EnumMember> {
        match target {
            TsType::Member(member) => member.value.matches(value).then(|| member.as_ref().clone()),
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.member_at(value, inner, seen)
            }
            TsType::Reference { target, .. } => seen
                .insert(target.clone())
                .then(|| self.member_at(value, &self.declared(target), seen))
                .flatten(),
            TsType::Union(types) => types.iter().find_map(|ty| self.member_at(value, ty, seen)),
            _ => None,
        }
    }

    pub fn leaf(&self, ty: &TsType, path: &[String]) -> Option<TsType> {
        self.walk(ty, path, &mut HashMap::new())
    }

    fn walk(&self, ty: &TsType, path: &[String], found: &mut Leaves) -> Option<TsType> {
        let Some((first, rest)) = path.split_first() else {
            return Some(ty.clone());
        };
        let length = || self.walk(&TsType::Keyword("number"), rest, &mut Leaves::new());
        match ty {
            TsType::Keyword("any") => Some(TsType::Keyword("any")),
            TsType::Keyword("string") | TsType::Literal(EnumValue::String(_))
                if first == "length" =>
            {
                length()
            }
            TsType::Array { .. } if first == "length" => length(),
            TsType::Array { items, .. } if is_canonical_index(first) => {
                self.walk(items, rest, found)
            }
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.walk(inner, path, found)
            }
            TsType::Reference { target, .. } => {
                let key = (target.clone(), path.len());
                if let Some(leaf) = found.get(&key) {
                    return leaf.clone();
                }
                found.insert(key.clone(), None);
                let leaf = self.walk(&self.declared(target), path, found);
                found.insert(key, leaf.clone());
                leaf
            }
            TsType::Record(value) => self.walk(value, rest, found),
            TsType::Object(object) => {
                match object.fields.iter().find(|field| &field.name == first) {
                    Some(field) => self.walk(&field.ty, rest, found),
                    None => self.walk(object.index.as_ref()?, rest, found),
                }
            }
            TsType::Union(types) => {
                if self.is_any(ty) {
                    return Some(TsType::Keyword("any"));
                }
                types
                    .iter()
                    .filter(|ty| !matches!(ty, TsType::Keyword("null" | "undefined")))
                    .map(|ty| self.walk(ty, path, found))
                    .collect::<Option<Vec<_>>>()
                    .filter(|leaves| !leaves.is_empty())
                    .map(union)
            }
            TsType::Intersection(parts) => {
                let parts: Vec<&TsType> = parts.iter().map(|(ty, _)| ty).collect();
                self.walk_all(ty, &parts, path, found)
            }
            TsType::Tagged(tagged) => {
                let object = tag_object(tagged);
                self.walk_all(ty, &[&tagged.base, &object], path, found)
            }
            _ => None,
        }
    }

    fn walk_all(
        &self,
        whole: &TsType,
        parts: &[&TsType],
        path: &[String],
        found: &mut Leaves,
    ) -> Option<TsType> {
        if self.is_any(whole) {
            return Some(TsType::Keyword("any"));
        }
        intersection(
            parts
                .iter()
                .filter_map(|ty| self.walk(ty, path, found))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use specmint::plugin::{Plugin, naming_for};
    use specmint::testing::{config, spec};
    use specmint_plugin_ts::{TsOptions, TsPlugin};
    use std::fmt::Write as _;

    fn steps(shape: &str, first: &str, depth: usize) -> usize {
        let mut source = format!(
            "openapi: 3.0.3\ninfo: {{ title: t, version: \"1\" }}\npaths: {{}}\ncomponents:\n  schemas:\n    T0: {first}\n",
        );
        for at in 1..=depth {
            let schemas = shape
                .replace("$N", &at.to_string())
                .replace("$B", &(at - 1).to_string());
            let _ = writeln!(source, "    {schemas}");
        }
        let (spec, config) = (spec(&source), config(json!({ "plugins": { "ts": true } })));
        let naming = naming_for([&TsPlugin as &dyn Plugin], &config, &spec).unwrap();
        let styles = TsOptions::from_config(&config).unwrap().styles().unwrap();
        let types = Types::new(SchemaTypeNames::new(&naming, &styles, &spec.schemas));
        let top = TsType::Reference {
            target: format!("T{depth}"),
            printed: format!("T{depth}"),
        };
        let path = ["next".to_string()];
        if let Some(leaf) = types.leaf(&top, &path) {
            types.fits(&leaf, &TsType::Keyword("number"));
        }
        types.is_list(&top);
        types.is_any(&top);
        types.accepts(&json!({ "next": 1 }), &top);
        types.describe(&top);
        types.steps.get()
    }

    #[test]
    fn a_page_type_reached_by_two_paths_is_walked_once() {
        let twice = r##"T$N: { allOf: [ { $ref: "#/components/schemas/T$B" }, { $ref: "#/components/schemas/T$B" } ] }"##;
        let union = r##"T$N: { anyOf: [ { $ref: "#/components/schemas/T$B" }, { type: object, properties: { next: { $ref: "#/components/schemas/T$B" } } } ] }"##;
        let object = "{ type: object, properties: { next: { type: integer } } }";
        for (shape, first) in [
            (twice, object),
            (union, object),
            (twice, "{ type: integer }"),
        ] {
            let (half, whole) = (steps(shape, first, 50), steps(shape, first, 100));
            assert!(half > 0, "{shape}");
            assert!(
                whole <= half * 5,
                "{shape} took {half} steps at depth 50 and {whole} at depth 100"
            );
        }
    }
}
