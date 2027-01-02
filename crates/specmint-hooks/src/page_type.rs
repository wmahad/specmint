use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;

use serde_json::Value;

use specmint::adapter::EnumValue;
use specmint_plugin_ts::{
    EnumMember, ObjectField, ObjectType, OptionalType, SchemaTypeNames, TaggedType, TsType,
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

type Primitives = HashMap<String, Option<Vec<TsType>>>;
type Leaves = HashMap<(String, usize), Option<TsType>>;
type Shapes = HashMap<String, Option<Rc<Shape>>>;
type Flags = RefCell<HashMap<String, bool>>;
type Pairs = Settled<(String, String, Site)>;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Site {
    nested: bool,
    weak: bool,
}

const NESTED: Site = Site {
    nested: true,
    weak: true,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Extent {
    Unknown,
    Other,
    Part,
    Whole,
}

struct Shape {
    object: ObjectType,
    extent: Extent,
}

impl Shape {
    fn of(extent: Extent) -> Self {
        Self {
            object: ObjectType {
                fields: Vec::new(),
                index: None,
                interface: false,
            },
            extent,
        }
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
    declarations: RefCell<HashMap<String, Rc<TsType>>>,
    shapes: RefCell<Shapes>,
    merging: RefCell<HashSet<String>>,
    included: RefCell<HashMap<String, Rc<HashSet<String>>>>,
    weak: Flags,
    any: Flags,
    primitives: Flags,
    built_in: Flags,
    steps: Cell<usize>,
}

impl<'s> Types<'s> {
    pub fn new(names: SchemaTypeNames<'s>) -> Self {
        Self {
            names,
            declarations: RefCell::default(),
            shapes: RefCell::default(),
            merging: RefCell::default(),
            included: RefCell::default(),
            weak: RefCell::default(),
            any: RefCell::default(),
            primitives: RefCell::default(),
            built_in: RefCell::default(),
            steps: Cell::new(0),
        }
    }

    fn step(&self) {
        self.steps.set(self.steps.get() + 1);
    }

    fn declared(&self, target: &str) -> Rc<TsType> {
        self.step();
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

    fn any_of(&self, ty: &TsType, flags: &Flags, test: &dyn Fn(&TsType) -> bool) -> bool {
        let mut seen = HashSet::new();
        let found = self.any_in(ty, &mut seen, flags, test);
        if !found {
            flags
                .borrow_mut()
                .extend(seen.into_iter().map(|target| (target, false)));
        }
        found
    }

    fn any_in(
        &self,
        ty: &TsType,
        seen: &mut HashSet<String>,
        flags: &Flags,
        test: &dyn Fn(&TsType) -> bool,
    ) -> bool {
        if test(ty) {
            return true;
        }
        match ty {
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.any_in(inner, seen, flags, test)
            }
            TsType::Reference { target, .. } => {
                if let Some(found) = flags.borrow().get(target) {
                    return *found;
                }
                let found = seen.insert(target.clone())
                    && self.any_in(&self.declared(target), seen, flags, test);
                if found {
                    flags.borrow_mut().insert(target.clone(), true);
                }
                found
            }
            TsType::Union(types) => types.iter().any(|ty| self.any_in(ty, seen, flags, test)),
            TsType::Intersection(parts) => parts
                .iter()
                .any(|(ty, _)| self.any_in(ty, seen, flags, test)),
            TsType::Tagged(tagged) => self.any_in(&tagged.base, seen, flags, test),
            _ => false,
        }
    }

    pub fn is_any(&self, ty: &TsType) -> bool {
        self.any_of(ty, &self.any, &|ty| matches!(ty, TsType::Keyword("any")))
    }

    pub fn holds_null(&self, ty: &TsType) -> bool {
        self.accepts(&Value::Null, ty)
    }

    fn holds_undefined(&self, ty: &TsType) -> bool {
        self.is_any(ty) || Settled::until_stable(|settled| self.undefined_in(ty, settled))
    }

    fn undefined_in(&self, ty: &TsType, settled: &mut Settled<String>) -> bool {
        match ty {
            TsType::Keyword(keyword) => matches!(*keyword, "undefined" | "unknown"),
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.undefined_in(inner, settled)
            }
            TsType::Reference { target, .. } => settled.holds(target.clone(), |settled| {
                self.undefined_in(&self.declared(target), settled)
            }),
            TsType::Union(types) => types.iter().any(|ty| self.undefined_in(ty, settled)),
            TsType::Intersection(parts) => {
                parts.iter().all(|(ty, _)| self.undefined_in(ty, settled))
            }
            _ => false,
        }
    }

    fn has_question_token(&self, field: &ObjectField) -> bool {
        field.optional && self.names.optional_type() != OptionalType::Undefined
    }

    fn admits_undefined(&self, field: &ObjectField) -> bool {
        field.optional && self.names.optional_type() != OptionalType::QuestionToken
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

    pub fn holds_only_null(&self, ty: &TsType) -> bool {
        self.primitives_in(ty, &mut Primitives::new())
            .is_some_and(|primitives| primitives.is_empty())
    }

    fn primitives_in(&self, ty: &TsType, found: &mut Primitives) -> Option<Vec<TsType>> {
        match ty {
            TsType::Keyword("null" | "undefined") => Some(Vec::new()),
            TsType::Keyword("string" | "number" | "boolean" | "bigint")
            | TsType::Literal(_)
            | TsType::Member(_) => Some(vec![ty.clone()]),
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.primitives_in(inner, found)
            }
            TsType::Reference { target, .. } => {
                if let Some(primitives) = found.get(target) {
                    return primitives.clone();
                }
                found.insert(target.clone(), None);
                let primitives = self.primitives_in(&self.declared(target), found);
                found.insert(target.clone(), primitives.clone());
                primitives
            }
            TsType::Union(types) => types
                .iter()
                .map(|ty| self.primitives_in(ty, found))
                .collect::<Option<Vec<_>>>()
                .map(|types| distinct(types.concat())),
            TsType::Intersection(parts) => parts
                .iter()
                .filter_map(|(ty, _)| self.primitives_in(ty, found))
                .reduce(|left, right| {
                    distinct(left.iter().flat_map(|ty| {
                        right
                            .iter()
                            .filter_map(move |other| self.narrower(ty, other))
                    }))
                }),
            _ => None,
        }
    }

    fn narrower(&self, left: &TsType, right: &TsType) -> Option<TsType> {
        if self.fits(left, right) {
            Some(left.clone())
        } else {
            self.fits(right, left).then(|| right.clone())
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
        let top = Site {
            nested: false,
            weak: true,
        };
        !Settled::until_stable(|differ| !self.assignable(source, target, top, differ))
    }

    fn assignable(&self, source: &TsType, target: &TsType, site: Site, differ: &mut Pairs) -> bool {
        if matches!(target, TsType::Keyword("unknown"))
            || matches!(source, TsType::Keyword("never"))
            || self.is_any(source)
            || self.is_any(target)
            || source == target
        {
            return true;
        }
        match source {
            TsType::Union(types) => {
                return types
                    .iter()
                    .all(|ty| self.assignable(ty, target, site, differ));
            }
            TsType::Nullable(inner) => {
                return (!site.nested || self.holds_null(target))
                    && self.assignable(inner, target, site, differ);
            }
            TsType::Keyword("null") => return !site.nested || self.holds_null(target),
            TsType::Keyword("undefined") => return !site.nested || self.holds_undefined(target),
            TsType::Declared { ty, .. } => return self.assignable(ty, target, site, differ),
            TsType::Reference { target: name, .. } => {
                if self.names_reference(target, name) {
                    return true;
                }
                let key = (name.clone(), format!("{target:?}"), site);
                return !differ.holds(key, |differ| {
                    !self.assignable(&self.declared(name), target, site, differ)
                });
            }
            TsType::Intersection(parts) => {
                let mut known = parts
                    .iter()
                    .map(|(ty, _)| ty)
                    .filter(|ty| !matches!(ty, TsType::Keyword("unknown")));
                if let (Some(only), None) = (known.next(), known.next()) {
                    return self.assignable(only, target, site, differ);
                }
            }
            _ => {}
        }
        match target {
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.assignable(source, inner, site, differ)
            }
            TsType::Reference { target: name, .. } => {
                let key = (format!("{source:?}"), name.clone(), site);
                !differ.holds(key, |differ| {
                    !self.assignable(source, &self.declared(name), site, differ)
                })
            }
            TsType::Intersection(parts) => {
                if site.weak && self.shares_no_property(source, target) {
                    return false;
                }
                let part = Site {
                    weak: false,
                    ..site
                };
                if !matches!(source, TsType::Tagged(_))
                    && let Some(wanted) = self.object_of(target)
                    && wanted.object.index.is_none()
                {
                    let wanted = TsType::Object(Box::new(wanted.object.clone()));
                    return self.plain(source, &wanted, part, differ);
                }
                parts
                    .iter()
                    .all(|(ty, _)| self.assignable(source, ty, part, differ))
            }
            TsType::Tagged(tagged) => {
                self.assignable(source, &tagged.base, site, differ)
                    && self.assignable(source, &tag_object(tagged), site, differ)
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
                        .any(|ty| self.assignable(source, ty, site, differ))
                    || matches!(source, TsType::Intersection(parts) if parts.iter().any(|(ty, _)| {
                        self.mixes_primitive(ty) && self.assignable(ty, target, site, differ)
                    }))
            }
            _ => self.plain(source, target, site, differ),
        }
    }

    fn plain(&self, source: &TsType, target: &TsType, site: Site, differ: &mut Pairs) -> bool {
        if site.weak && self.shares_no_property(source, target) {
            return false;
        }
        match (source, target) {
            (TsType::Intersection(parts), _) => {
                let indexed = match target {
                    TsType::Record(_) => true,
                    TsType::Object(wanted) => wanted.index.is_some(),
                    _ => false,
                };
                let shape = self.shape_of(source);
                if let (Some(shape), TsType::Object(wanted)) = (&shape, target)
                    && !self.shared_fields(&shape.object, wanted, differ)
                {
                    return false;
                }
                let extent = shape.as_ref().map(|shape| shape.extent);
                let whole = extent == Some(Extent::Whole);
                let fits = shape.is_some_and(|shape| match target {
                    TsType::Object(wanted) => {
                        (whole || (!indexed && extent == Some(Extent::Part)))
                            && self.objects(&shape.object, wanted, differ)
                    }
                    TsType::Record(value) => {
                        whole && self.object_to_record(&shape.object, value, differ)
                    }
                    _ => false,
                });
                if fits {
                    return true;
                }
                if indexed && self.mixes_primitive(source) {
                    return false;
                }
                if !indexed && whole && matches!(target, TsType::Object(_)) {
                    return false;
                }
                let part = Site {
                    weak: false,
                    ..site
                };
                parts
                    .iter()
                    .filter(|(ty, _)| {
                        !indexed
                            || self
                                .object_of(ty)
                                .is_none_or(|own| own.object.index.is_some())
                    })
                    .any(|(ty, _)| self.assignable(ty, target, part, differ))
            }
            (TsType::Tagged(tagged), _) => {
                self.assignable(&tagged.base, target, site, differ)
                    || self.assignable(&tag_object(tagged), target, site, differ)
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
                self.assignable(left, right, NESTED, differ)
            }
            (TsType::Record(left), TsType::Record(right)) => {
                self.assignable(left, right, NESTED, differ)
            }
            (TsType::Record(value), TsType::Object(object)) => {
                object
                    .fields
                    .iter()
                    .all(|field| self.has_question_token(field))
                    && object
                        .index
                        .as_ref()
                        .is_none_or(|index| self.assignable(value, index, NESTED, differ))
            }
            (TsType::Object(object), TsType::Record(value)) => {
                self.object_to_record(object, value, differ)
            }
            (TsType::Object(own), TsType::Object(wanted)) => self.objects(own, wanted, differ),
            _ => false,
        }
    }

    fn mixes_built_in(&self, ty: &TsType) -> bool {
        self.mixes_primitive(ty)
            || self.any_of(ty, &self.built_in, &|ty| {
                matches!(ty, TsType::Array { .. } | TsType::Keyword("Date" | "Blob"))
            })
    }

    fn mixes_primitive(&self, ty: &TsType) -> bool {
        self.any_of(ty, &self.primitives, &|ty| {
            matches!(
                ty,
                TsType::Keyword("string" | "number" | "boolean" | "bigint")
                    | TsType::Literal(_)
                    | TsType::Member(_)
            )
        })
    }

    fn field_to_index(&self, field: &ObjectField, index: &TsType, differ: &mut Pairs) -> bool {
        (!self.admits_undefined(field) || self.holds_undefined(index))
            && self.assignable(&field.ty, index, NESTED, differ)
    }

    fn object_to_record(&self, own: &ObjectType, value: &TsType, differ: &mut Pairs) -> bool {
        (!own.interface || own.index.is_some())
            && own
                .fields
                .iter()
                .all(|field| self.field_to_index(field, value, differ))
            && own
                .index
                .as_ref()
                .is_none_or(|index| self.assignable(index, value, NESTED, differ))
    }

    fn objects(&self, own: &ObjectType, wanted: &ObjectType, differ: &mut Pairs) -> bool {
        wanted.fields.iter().all(|field| {
            self.has_question_token(field)
                || own.fields.iter().any(|other| other.name == field.name)
        }) && self.shared_fields(own, wanted, differ)
            && wanted
                .index
                .as_ref()
                .is_none_or(|index| self.object_to_record(own, index, differ))
    }

    fn shared_fields(&self, own: &ObjectType, wanted: &ObjectType, differ: &mut Pairs) -> bool {
        wanted.fields.iter().all(|field| {
            own.fields
                .iter()
                .find(|other| other.name == field.name)
                .is_none_or(|other| {
                    (self.has_question_token(field) || !self.has_question_token(other))
                        && (!self.admits_undefined(other)
                            || self.admits_undefined(field)
                            || self.holds_undefined(&field.ty))
                        && self.assignable(&other.ty, &field.ty, NESTED, differ)
                })
        })
    }

    fn intersection(&self, types: Vec<TsType>) -> Option<TsType> {
        let mut types = distinct(types.into_iter().flat_map(|ty| match ty {
            TsType::Intersection(parts) => parts.into_iter().map(|(ty, _)| ty).collect(),
            other => vec![other],
        }));
        if types.len() > 1 {
            types = self.without_included(types);
        }
        match types.len() {
            0 | 1 => types.pop(),
            _ => Some(TsType::Intersection(
                types.into_iter().map(|ty| (ty, false)).collect(),
            )),
        }
    }

    fn without_included(&self, types: Vec<TsType>) -> Vec<TsType> {
        let mut kept: Vec<TsType> = Vec::new();
        for ty in types {
            if let TsType::Reference { target, .. } = &ty {
                if kept.iter().any(|other| self.includes(other, target)) {
                    continue;
                }
                let included = self.included(target);
                kept.retain(|other| {
                    !matches!(other, TsType::Reference { target, .. } if included.contains(target))
                });
            }
            kept.push(ty);
        }
        kept
    }

    fn includes(&self, ty: &TsType, name: &str) -> bool {
        matches!(ty, TsType::Reference { target, .. } if self.included(target).contains(name))
    }

    fn included(&self, name: &str) -> Rc<HashSet<String>> {
        if let Some(included) = self.included.borrow().get(name) {
            return included.clone();
        }
        let mut included = HashSet::new();
        self.include(&self.declared(name), &mut included);
        let included = Rc::new(included);
        self.included
            .borrow_mut()
            .insert(name.to_string(), included.clone());
        included
    }

    fn include(&self, ty: &TsType, names: &mut HashSet<String>) {
        match ty {
            TsType::Reference { target, .. } => {
                if names.insert(target.clone()) {
                    if let Some(included) = self.included.borrow().get(target) {
                        names.extend(included.iter().cloned());
                        return;
                    }
                    self.include(&self.declared(target), names);
                }
            }
            TsType::Declared { ty, .. } => self.include(ty, names),
            TsType::Intersection(parts) => {
                for (ty, _) in parts {
                    self.include(ty, names);
                }
            }
            _ => {}
        }
    }

    fn merged(&self, parts: &[(TsType, bool)]) -> Option<Shape> {
        let mut merged = Shape::of(Extent::Unknown);
        for (part, _) in parts {
            self.step();
            let shape = self.shape_of(part)?;
            merged.extent = match (merged.extent, shape.extent) {
                (Extent::Unknown, other) | (other, Extent::Unknown) => other,
                (left, right) if left == right => left,
                _ => Extent::Part,
            };
            self.merge(&mut merged.object, &shape.object);
        }
        Some(merged)
    }

    fn merge(&self, merged: &mut ObjectType, object: &ObjectType) {
        merged.interface |= object.interface;
        merged.index = match (merged.index.take(), object.index.clone()) {
            (Some(left), Some(right)) => self.intersection(vec![left, right]),
            (left, right) => left.or(right),
        };
        for field in &object.fields {
            match merged.fields.iter_mut().find(|own| own.name == field.name) {
                Some(own) => {
                    own.optional &= field.optional;
                    if let Some(both) = self.intersection(vec![own.ty.clone(), field.ty.clone()]) {
                        own.ty = both;
                    }
                }
                None => merged.fields.push(field.clone()),
            }
        }
    }

    fn object_of(&self, ty: &TsType) -> Option<Rc<Shape>> {
        self.shape_of(ty)
            .filter(|shape| shape.extent == Extent::Whole)
    }

    fn shape_of(&self, ty: &TsType) -> Option<Rc<Shape>> {
        let shape = match ty {
            TsType::Declared { ty, .. } => return self.shape_of(ty),
            TsType::Reference { .. } | TsType::Intersection(_) => {
                let key = format!("{ty:?}");
                if let Some(shape) = self.shapes.borrow().get(&key) {
                    return shape.clone();
                }
                if !self.merging.borrow_mut().insert(key.clone()) {
                    return None;
                }
                let shape = match ty {
                    TsType::Reference { target, .. } => self.shape_of(&self.declared(target)),
                    TsType::Intersection(parts) => self.merged(parts).map(Rc::new),
                    _ => None,
                };
                self.merging.borrow_mut().remove(&key);
                self.shapes.borrow_mut().insert(key, shape.clone());
                return shape;
            }
            TsType::Object(object) => Shape {
                object: object.as_ref().clone(),
                extent: Extent::Whole,
            },
            TsType::Record(value) => {
                let mut shape = Shape::of(Extent::Whole);
                shape.object.index = Some(value.as_ref().clone());
                shape
            }
            TsType::Nullable(inner) => {
                let inner = self.shape_of(inner)?;
                Shape {
                    object: inner.object.clone(),
                    extent: match inner.extent {
                        Extent::Whole => Extent::Part,
                        other => other,
                    },
                }
            }
            TsType::Keyword("unknown") => Shape::of(Extent::Unknown),
            _ => Shape::of(Extent::Other),
        };
        Some(Rc::new(shape))
    }

    fn shares_no_property(&self, source: &TsType, target: &TsType) -> bool {
        if !self.is_weak(target) {
            return false;
        }
        let mut own = HashSet::new();
        self.property_names(source, &mut HashSet::new(), &mut own);
        let mut wanted = HashSet::new();
        self.property_names(target, &mut HashSet::new(), &mut wanted);
        own.is_disjoint(&wanted) && (!own.is_empty() || self.mixes_built_in(source))
    }

    fn is_weak(&self, ty: &TsType) -> bool {
        match ty {
            TsType::Object(object) => {
                object.index.is_none()
                    && !object.fields.is_empty()
                    && object
                        .fields
                        .iter()
                        .all(|field| self.has_question_token(field))
            }
            TsType::Reference { target, .. } => {
                if let Some(weak) = self.weak.borrow().get(target) {
                    return *weak;
                }
                let weak = self.object_of(ty).is_some() && self.is_weak(&self.declared(target));
                self.weak.borrow_mut().insert(target.clone(), weak);
                weak
            }
            TsType::Declared { ty, .. } => self.is_weak(ty),
            TsType::Intersection(parts) => parts.iter().all(|(ty, _)| self.is_weak(ty)),
            _ => false,
        }
    }

    fn property_names(&self, ty: &TsType, seen: &mut HashSet<String>, names: &mut HashSet<String>) {
        if let Some(own) = self.object_of(ty) {
            names.extend(own.object.fields.iter().map(|field| field.name.clone()));
            return;
        }
        match ty {
            TsType::Reference { target, .. } => {
                if seen.insert(target.clone()) {
                    self.property_names(&self.declared(target), seen, names);
                }
            }
            TsType::Nullable(inner) | TsType::Declared { ty: inner, .. } => {
                self.property_names(inner, seen, names);
            }
            TsType::Intersection(parts) => {
                for (ty, _) in parts {
                    self.property_names(ty, seen, names);
                }
            }
            TsType::Tagged(tagged) => {
                names.insert(tagged.property.clone());
                self.property_names(&tagged.base, seen, names);
            }
            _ => {}
        }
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
            &Flags::default(),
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
                object.fields.iter().all(|field| {
                    self.has_question_token(field) || entries.contains_key(&field.name)
                }) && entries.iter().all(|(name, value)| {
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
        self.intersection(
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

    fn with_types<T>(schemas: &str, check: impl FnOnce(&Types) -> T) -> T {
        let source = format!(
            "openapi: 3.0.3\ninfo: {{ title: t, version: \"1\" }}\npaths: {{}}\ncomponents:\n  schemas:\n{schemas}",
        );
        let (spec, config) = (spec(&source), config(json!({ "plugins": { "ts": true } })));
        let naming = naming_for([&TsPlugin as &dyn Plugin], &config, &spec).unwrap();
        let styles = TsOptions::from_config(&config).unwrap().styles().unwrap();
        check(&Types::new(SchemaTypeNames::new(
            &naming,
            &styles,
            &spec.schemas,
        )))
    }

    fn named(name: &str) -> TsType {
        TsType::Reference {
            target: name.to_string(),
            printed: name.to_string(),
        }
    }

    fn steps(shape: &str, first: &str, depth: usize) -> usize {
        let mut schemas = format!("    T0: {first}\n");
        for at in 1..=depth {
            let level = shape
                .replace("$N", &at.to_string())
                .replace("$B", &(at - 1).to_string());
            let _ = writeln!(schemas, "    {level}");
        }
        with_types(&schemas, |types| {
            let top = named(&format!("T{depth}"));
            let path = ["next".to_string()];
            if let Some(leaf) = types.leaf(&top, &path) {
                types.fits(&leaf, &TsType::Keyword("number"));
            }
            types.is_list(&top);
            types.is_any(&top);
            types.holds_only_null(&top);
            types.accepts(&json!({ "next": 1 }), &top);
            types.describe(&top);
            types.steps.get()
        })
    }

    fn fit_steps(last: &str, depth: usize) -> usize {
        let mut schemas = String::new();
        for (name, first) in [("P", "{ type: string }"), ("Q", last)] {
            let _ = writeln!(
                schemas,
                "    {name}0: {{ type: object, properties: {{ id: {first} }} }}"
            );
            for at in 1..=depth {
                let below = format!("{{ $ref: \"#/components/schemas/{name}{}\" }}", at - 1);
                let _ = writeln!(
                    schemas,
                    "    {name}A{at}: {{ allOf: [ {below}, {{ type: object, properties: {{ a: {{ type: string }} }} }} ] }}\n    {name}B{at}: {{ allOf: [ {below}, {{ type: object, properties: {{ b: {below} }} }} ] }}\n    {name}{at}: {{ allOf: [ {{ $ref: \"#/components/schemas/{name}A{at}\" }}, {{ $ref: \"#/components/schemas/{name}B{at}\" }} ] }}",
                );
            }
        }
        with_types(&schemas, |types| {
            let (source, target) = (named(&format!("Q{depth}")), named(&format!("P{depth}")));
            assert_eq!(types.fits(&source, &target), last == "{ type: string }");
            types.steps.get()
        })
    }

    #[test]
    fn nested_all_of_objects_are_compared_in_steps_that_grow_with_their_depth() {
        for last in ["{ type: string }", "{ type: integer }"] {
            let (half, whole) = (fit_steps(last, 20), fit_steps(last, 40));
            assert!(half > 0, "{last}");
            assert!(
                whole <= half * 5 / 2,
                "{last} took {half} steps at depth 20 and {whole} at depth 40"
            );
        }
    }

    #[test]
    fn a_schema_that_reaches_itself_through_all_of_gets_one_answer_in_any_order() {
        let schemas = r##"    A: { allOf: [ { $ref: "#/components/schemas/B" }, { type: object, properties: { a: { type: string } } } ] }
    B: { allOf: [ { $ref: "#/components/schemas/A" }, { type: object, properties: { b: { type: string } } } ] }
"##;
        let fields = |order: [&str; 2]| {
            with_types(schemas, |types| {
                let mut found = order.map(|name| {
                    let shape = types.shape_of(&named(name));
                    let names = shape.map(|shape| shape.object.fields.len());
                    (name.to_string(), names)
                });
                found.sort();
                found
            })
        };
        assert_eq!(fields(["A", "B"]), fields(["B", "A"]));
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
