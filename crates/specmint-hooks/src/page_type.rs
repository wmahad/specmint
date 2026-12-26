use serde_json::Value;

use specmint::adapter::EnumValue;
use specmint_plugin_ts::{
    EnumMember, ObjectField, ObjectType, SchemaTypeNames, TaggedType, TsType,
};

const MAX_DEPTH: usize = 64;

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

fn matches_value(expected: &EnumValue, value: &Value) -> bool {
    match (expected, value) {
        (EnumValue::String(expected), Value::String(value)) => expected == value,
        (EnumValue::Number(expected), Value::Number(value)) => value.as_f64() == Some(*expected),
        (EnumValue::Bool(expected), Value::Bool(value)) => expected == value,
        (EnumValue::Null, Value::Null) => true,
        _ => false,
    }
}

fn is_canonical_index(segment: &str) -> bool {
    segment
        .parse::<u32>()
        .is_ok_and(|index| index.to_string() == segment)
}

fn union(mut types: Vec<TsType>) -> TsType {
    if types.len() == 1 {
        types.remove(0)
    } else {
        TsType::Union(types)
    }
}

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
}

impl Types<'_> {
    fn declared(&self, target: &str) -> TsType {
        self.names
            .declaration_of(target)
            .ok()
            .flatten()
            .unwrap_or(TsType::Keyword("unknown"))
    }

    fn any_of(&self, ty: &TsType, depth: usize, test: &dyn Fn(&TsType) -> bool) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        if test(ty) {
            return true;
        }
        let next = depth + 1;
        match ty {
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.any_of(inner, next, test)
            }
            TsType::Reference { target, .. } => self.any_of(&self.declared(target), next, test),
            TsType::Union(types) => types.iter().any(|ty| self.any_of(ty, next, test)),
            TsType::Intersection(parts) => parts.iter().any(|(ty, _)| self.any_of(ty, next, test)),
            TsType::Tagged(tagged) => self.any_of(&tagged.base, next, test),
            _ => false,
        }
    }

    pub fn is_any(&self, ty: &TsType) -> bool {
        self.any_of(ty, 0, &|ty| matches!(ty, TsType::Keyword("any")))
    }

    pub fn holds_null(&self, ty: &TsType) -> bool {
        self.any_of(ty, 0, &|ty| {
            matches!(
                ty,
                TsType::Nullable(_) | TsType::Keyword("null" | "any" | "unknown")
            )
        })
    }

    fn every(&self, ty: &TsType, depth: usize, test: &dyn Fn(&TsType) -> bool) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let next = depth + 1;
        match ty {
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.every(inner, next, test)
            }
            TsType::Reference { target, .. } => self.every(&self.declared(target), next, test),
            TsType::Union(types) => types
                .iter()
                .filter(|ty| !matches!(ty, TsType::Keyword("null" | "undefined")))
                .all(|ty| self.every(ty, next, test)),
            TsType::Intersection(parts) => parts.iter().any(|(ty, _)| self.every(ty, next, test)),
            _ => test(ty),
        }
    }

    pub fn counter(&self, ty: &TsType) -> Option<Counter> {
        if self.every(ty, 0, &|ty| matches!(ty, TsType::Keyword("number" | "any"))) {
            Some(Counter::Number)
        } else if self.every(ty, 0, &|ty| matches!(ty, TsType::Keyword("bigint"))) {
            Some(Counter::Bigint)
        } else {
            None
        }
    }

    pub fn is_list(&self, ty: &TsType) -> bool {
        self.every(ty, 0, &|ty| {
            matches!(
                ty,
                TsType::Array { .. } | TsType::Keyword("any" | "unknown" | "null" | "undefined")
            )
        })
    }

    pub fn describe(&self, ty: &TsType) -> &'static str {
        self.describe_at(ty, 0)
    }

    fn describe_at(&self, ty: &TsType, depth: usize) -> &'static str {
        if depth > MAX_DEPTH {
            return "of an unknown type";
        }
        let next = depth + 1;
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
                self.describe_at(inner, next)
            }
            TsType::Reference { target, .. } => self.describe_at(&self.declared(target), next),
            TsType::Union(types) => {
                let mut described: Vec<&str> = types
                    .iter()
                    .filter(|ty| !matches!(ty, TsType::Keyword("null")))
                    .map(|ty| self.describe_at(ty, next))
                    .collect();
                described.dedup();
                match described.as_slice() {
                    [] => "null",
                    [only] => only,
                    _ => "a union",
                }
            }
            TsType::Intersection(parts) => {
                let mut described: Vec<&str> = parts
                    .iter()
                    .filter(|(ty, _)| !matches!(ty, TsType::Keyword("unknown")))
                    .map(|(ty, _)| self.describe_at(ty, next))
                    .collect();
                described.dedup();
                match described.as_slice() {
                    [only] => only,
                    _ => "an intersection",
                }
            }
        }
    }

    pub fn fits(&self, source: &TsType, target: &TsType) -> bool {
        self.assignable(source, target, false, &mut Vec::new())
    }

    fn assignable(
        &self,
        source: &TsType,
        target: &TsType,
        nested: bool,
        seen: &mut Vec<String>,
    ) -> bool {
        if seen.len() > MAX_DEPTH {
            return false;
        }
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
                    .all(|ty| self.assignable(ty, target, nested, seen));
            }
            TsType::Nullable(inner) => {
                return (!nested || self.holds_null(target))
                    && self.assignable(inner, target, nested, seen);
            }
            TsType::Keyword("null" | "undefined") => return !nested || self.holds_null(target),
            TsType::Declared { ty, .. } => return self.assignable(ty, target, nested, seen),
            TsType::Reference { target: name, .. } => {
                if self.names_reference(target, name, 0) || seen.contains(name) {
                    return true;
                }
                seen.push(name.clone());
                let fits = self.assignable(&self.declared(name), target, nested, seen);
                seen.pop();
                return fits;
            }
            _ => {}
        }
        match target {
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.assignable(source, inner, nested, seen)
            }
            TsType::Reference { target: name, .. } => {
                let key = format!("to {name}");
                if seen.contains(&key) {
                    return true;
                }
                seen.push(key);
                let fits = self.assignable(source, &self.declared(name), nested, seen);
                seen.pop();
                fits
            }
            TsType::Intersection(parts) => parts
                .iter()
                .all(|(ty, _)| self.assignable(source, ty, nested, seen)),
            TsType::Tagged(tagged) => {
                self.assignable(source, &tagged.base, nested, seen)
                    && self.assignable(source, &tag_object(tagged), nested, seen)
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
                        .any(|ty| self.assignable(source, ty, nested, seen))
            }
            _ => self.plain(source, target, nested, seen),
        }
    }

    fn plain(
        &self,
        source: &TsType,
        target: &TsType,
        nested: bool,
        seen: &mut Vec<String>,
    ) -> bool {
        match (source, target) {
            (TsType::Intersection(parts), _) => {
                if let (TsType::Object(wanted), Some(merged)) = (target, self.merged(parts)) {
                    return self.objects(&merged, wanted, seen);
                }
                parts
                    .iter()
                    .any(|(ty, _)| self.assignable(ty, target, nested, seen))
            }
            (TsType::Tagged(tagged), _) => {
                self.assignable(&tagged.base, target, nested, seen)
                    || self.assignable(&tag_object(tagged), target, nested, seen)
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
                self.assignable(left, right, true, seen)
            }
            (TsType::Record(left), TsType::Record(right)) => {
                self.assignable(left, right, true, seen)
            }
            (TsType::Record(value), TsType::Object(object)) => {
                object
                    .fields
                    .iter()
                    .all(|field| field.optional && self.assignable(value, &field.ty, true, seen))
                    && object
                        .index
                        .as_ref()
                        .is_none_or(|index| self.assignable(value, index, true, seen))
            }
            (TsType::Object(object), TsType::Record(value)) => {
                !object.interface
                    && object
                        .fields
                        .iter()
                        .all(|field| self.assignable(&field.ty, value, true, seen))
                    && object
                        .index
                        .as_ref()
                        .is_none_or(|index| self.assignable(index, value, true, seen))
            }
            (TsType::Object(own), TsType::Object(wanted)) => self.objects(own, wanted, seen),
            _ => false,
        }
    }

    fn objects(&self, own: &ObjectType, wanted: &ObjectType, seen: &mut Vec<String>) -> bool {
        wanted.fields.iter().all(|field| {
            match own.fields.iter().find(|other| other.name == field.name) {
                Some(other) => {
                    (field.optional || !other.optional)
                        && self.assignable(&other.ty, &field.ty, true, seen)
                }
                None => field.optional,
            }
        }) && wanted.index.as_ref().is_none_or(|index| {
            !own.interface
                && own
                    .fields
                    .iter()
                    .all(|field| self.assignable(&field.ty, index, true, seen))
                && own
                    .index
                    .as_ref()
                    .is_none_or(|own| self.assignable(own, index, true, seen))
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
                TsType::Reference { target, .. } => self.declared(target),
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

    fn names_reference(&self, ty: &TsType, name: &str, depth: usize) -> bool {
        match ty {
            TsType::Reference { target, .. } => target == name,
            TsType::Nullable(inner) => self.names_reference(inner, name, depth),
            TsType::Union(types) if depth < MAX_DEPTH => types
                .iter()
                .any(|ty| self.names_reference(ty, name, depth + 1)),
            _ => false,
        }
    }

    fn holds_literal(&self, ty: &TsType, value: &EnumValue) -> bool {
        self.any_of(
            ty,
            0,
            &|ty| matches!(ty, TsType::Literal(other) if other == value),
        )
    }

    pub fn accepts(&self, value: &Value, target: &TsType) -> bool {
        self.is_any(target) || self.accepts_at(value, target, 0)
    }

    fn accepts_at(&self, value: &Value, target: &TsType, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let next = depth + 1;
        match target {
            TsType::Keyword(keyword) => match *keyword {
                "any" | "unknown" => true,
                "null" => value.is_null(),
                "string" => value.is_string(),
                "number" => value.is_number(),
                "boolean" => value.is_boolean(),
                _ => false,
            },
            TsType::Nullable(inner) => value.is_null() || self.accepts_at(value, inner, next),
            TsType::Declared { ty, .. } => self.accepts_at(value, ty, next),
            TsType::Reference { target, .. } => {
                self.accepts_at(value, &self.declared(target), next)
            }
            TsType::Union(types) => types.iter().any(|ty| self.accepts_at(value, ty, next)),
            TsType::Intersection(parts) => {
                parts.iter().all(|(ty, _)| self.accepts_at(value, ty, next))
            }
            TsType::Tagged(tagged) => self.accepts_at(value, &tagged.base, next),
            TsType::Literal(expected) => matches_value(expected, value),
            TsType::Member(member) => value.is_number() && matches_value(&member.value, value),
            TsType::Array { items, .. } => value.as_array().is_some_and(|values| {
                values
                    .iter()
                    .all(|value| self.accepts_at(value, items, next))
            }),
            TsType::Record(item) => value.as_object().is_some_and(|entries| {
                entries
                    .values()
                    .all(|value| self.accepts_at(value, item, next))
            }),
            TsType::Object(object) => value.as_object().is_some_and(|entries| {
                object
                    .fields
                    .iter()
                    .all(|field| field.optional || entries.contains_key(&field.name))
                    && entries.iter().all(|(name, value)| {
                        match object.fields.iter().find(|field| &field.name == name) {
                            Some(field) => self.accepts_at(value, &field.ty, next),
                            None => object
                                .index
                                .as_ref()
                                .is_some_and(|index| self.accepts_at(value, index, next)),
                        }
                    })
            }),
        }
    }

    pub fn member(&self, value: &Value, target: &TsType) -> Option<EnumMember> {
        self.member_at(value, target, 0)
    }

    fn member_at(&self, value: &Value, target: &TsType, depth: usize) -> Option<EnumMember> {
        if depth > MAX_DEPTH {
            return None;
        }
        let next = depth + 1;
        match target {
            TsType::Member(member) => {
                matches_value(&member.value, value).then(|| member.as_ref().clone())
            }
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.member_at(value, inner, next)
            }
            TsType::Reference { target, .. } => self.member_at(value, &self.declared(target), next),
            TsType::Union(types) => types.iter().find_map(|ty| self.member_at(value, ty, next)),
            _ => None,
        }
    }

    pub fn leaf(&self, ty: &TsType, path: &[String]) -> Option<TsType> {
        self.walk(ty, path, 0)
    }

    fn walk(&self, ty: &TsType, path: &[String], depth: usize) -> Option<TsType> {
        if depth > MAX_DEPTH {
            return None;
        }
        let Some((first, rest)) = path.split_first() else {
            return Some(ty.clone());
        };
        let next = depth + 1;
        let length = || self.walk(&TsType::Keyword("number"), rest, next);
        match ty {
            TsType::Keyword("any") => Some(TsType::Keyword("any")),
            TsType::Keyword("string") | TsType::Literal(EnumValue::String(_))
                if first == "length" =>
            {
                length()
            }
            TsType::Array { .. } if first == "length" => length(),
            TsType::Array { items, .. } if is_canonical_index(first) => {
                self.walk(items, rest, next)
            }
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.walk(inner, path, next)
            }
            TsType::Reference { target, .. } => self.walk(&self.declared(target), path, next),
            TsType::Record(value) => self.walk(value, rest, next),
            TsType::Object(object) => {
                match object.fields.iter().find(|field| &field.name == first) {
                    Some(field) => self.walk(&field.ty, rest, next),
                    None => self.walk(object.index.as_ref()?, rest, next),
                }
            }
            TsType::Union(types) => {
                if self.is_any(ty) {
                    return Some(TsType::Keyword("any"));
                }
                types
                    .iter()
                    .filter(|ty| !matches!(ty, TsType::Keyword("null" | "undefined")))
                    .map(|ty| self.walk(ty, path, next))
                    .collect::<Option<Vec<_>>>()
                    .filter(|found| !found.is_empty())
                    .map(union)
            }
            TsType::Intersection(parts) => {
                let parts: Vec<&TsType> = parts.iter().map(|(ty, _)| ty).collect();
                self.walk_all(ty, &parts, path, next)
            }
            TsType::Tagged(tagged) => {
                let object = tag_object(tagged);
                self.walk_all(ty, &[&tagged.base, &object], path, next)
            }
            _ => None,
        }
    }

    fn walk_all(
        &self,
        whole: &TsType,
        parts: &[&TsType],
        path: &[String],
        depth: usize,
    ) -> Option<TsType> {
        if self.is_any(whole) {
            return Some(TsType::Keyword("any"));
        }
        let mut found: Vec<TsType> = parts
            .iter()
            .filter_map(|ty| self.walk(ty, path, depth))
            .collect();
        match found.len() {
            0 => None,
            1 => found.pop(),
            _ => Some(TsType::Intersection(
                found.into_iter().map(|ty| (ty, false)).collect(),
            )),
        }
    }
}
