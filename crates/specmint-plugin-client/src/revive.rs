use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt::Write as _;

use indexmap::{IndexMap, IndexSet};
use specmint::adapter::{
    Discriminator, EnumValue, MemberTag, OperationNode, PrimitiveKind, SchemaMap, SchemaNode,
    fixed_values,
};
use specmint::config::{IntegerType, Mapped, TypeMapping};
use specmint::naming::{Naming, object_key, quote};

pub const REVIVERS_FILE: &str = "revivers.ts";
pub const REVIVERS_IMPORT: &str = "specmintRevivers";

const HELPERS: &str = r#"export type Reviver = (value: unknown) => unknown;

export function toDate(value: unknown): unknown {
  if (typeof value !== 'string') return value;
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date;
}

export function fields(value: unknown, revivers: Record<string, Reviver>, rest?: Reviver): unknown {
  if (typeof value !== 'object' || value === null || Object.getPrototypeOf(value) !== Object.prototype) return value;
  const out: Record<string, unknown> = { ...value };
  for (const [key, entry] of Object.entries(out)) {
    const reviver = Object.prototype.hasOwnProperty.call(revivers, key) ? revivers[key] : rest;
    if (reviver && entry !== undefined) out[key] = reviver(entry);
  }
  return out;
}

export function items(value: unknown, reviver: Reviver): unknown {
  return Array.isArray(value) ? value.map(reviver) : value;
}

export function byTag(value: unknown, property: string, revivers: Record<string, Reviver>): unknown {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return value;
  const tag = String((value as Record<string, unknown>)[property]);
  const reviver = Object.prototype.hasOwnProperty.call(revivers, tag) ? revivers[tag] : undefined;
  return reviver ? reviver(value) : value;
}
"#;

const BIGINT_HELPERS: &str = r#"
export function toBigInt(value: unknown): unknown {
  if (value instanceof ExactInteger) return BigInt(value.source);
  if (typeof value === 'number' && Number.isInteger(value)) return BigInt(value);
  if (typeof value === 'string' && /^-?\d+$/.test(value)) return BigInt(value);
  return value;
}

export function numberToBigInt(value: unknown): unknown {
  return typeof value === 'string' ? value : toBigInt(value);
}

export class ExactInteger {
  readonly source: string;

  constructor(source: string) {
    this.source = source;
  }
}

export function parseExact(text: string): unknown {
  return JSON.parse(text, (_key: string, value: unknown, context?: { source?: string }) => {
    if (typeof value !== 'number' || Number.isSafeInteger(value)) return value;
    const source = context?.source;
    return source !== undefined && /^-?\d+$/.test(source) ? new ExactInteger(source) : value;
  });
}

export function settle(value: unknown): unknown {
  if (value instanceof ExactInteger) return Number(value.source);
  if (Array.isArray(value)) return value.map(settle);
  if (typeof value !== 'object' || value === null || Object.getPrototypeOf(value) !== Object.prototype) return value;
  const out: Record<string, unknown> = { ...value };
  for (const [key, entry] of Object.entries(out)) out[key] = settle(entry);
  return out;
}
"#;

pub struct OperationReviver {
    pub reviver: String,
    pub exact: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Needed {
    Schema(String),
    Union(Vec<SchemaNode>),
}

#[derive(Default)]
struct Leaves<'s> {
    strings: Vec<bool>,
    numbers: Vec<bool>,
    arrays: Vec<&'s SchemaNode>,
    objects: Vec<ObjectView<'s>>,
    anything: bool,
}

#[derive(Default)]
struct ObjectView<'s> {
    properties: IndexMap<&'s str, &'s SchemaNode>,
    additional: Option<&'s SchemaNode>,
}

pub struct Revivers<'a> {
    schemas: &'a SchemaMap,
    naming: &'a Naming,
    mapping: TypeMapping,
    needed: RefCell<Vec<Needed>>,
    imported_unions: RefCell<HashSet<usize>>,
    ambiguous: RefCell<IndexSet<String>>,
}

impl<'a> Revivers<'a> {
    pub fn new(schemas: &'a SchemaMap, naming: &'a Naming, mapping: TypeMapping) -> Self {
        Self {
            schemas,
            naming,
            mapping,
            needed: RefCell::default(),
            imported_unions: RefCell::default(),
            ambiguous: RefCell::default(),
        }
    }

    pub fn ambiguities(&self) -> Vec<String> {
        self.ambiguous.borrow().iter().cloned().collect()
    }

    fn needs(&self, schema: &SchemaNode) -> bool {
        schema.reaches(self.schemas, &|node| self.mapping.of(node).is_some())
    }

    fn function_name(&self, schema_name: &str) -> String {
        format!("revive{}", self.naming.schema_type_name(schema_name))
    }

    fn need(&self, needed: Needed) -> usize {
        let mut all = self.needed.borrow_mut();
        all.iter()
            .position(|existing| *existing == needed)
            .unwrap_or_else(|| {
                all.push(needed);
                all.len() - 1
            })
    }

    fn union_name(&self, index: usize) -> String {
        format!("union{index}")
    }

    fn expr(&self, schema: &SchemaNode, value: &str, prefix: &str, at: &str) -> Option<String> {
        if !self.needs(schema) {
            return None;
        }
        match schema {
            SchemaNode::Ref { name } => {
                self.need(Needed::Schema(name.clone()));
                Some(format!("{prefix}{}({value})", self.function_name(name)))
            }
            SchemaNode::Primitive { .. } => Some(match self.mapping.of(schema)? {
                Mapped::Date => format!("{prefix}toDate({value})"),
                Mapped::Bigint => format!("{prefix}toBigInt({value})"),
            }),
            SchemaNode::Object {
                properties,
                additional_properties,
                ..
            } => {
                let rest = additional_properties
                    .as_deref()
                    .and_then(|additional| self.expr(additional, "v", prefix, &format!("{at}[*]")));
                let entries = properties
                    .iter()
                    .filter_map(|(key, property)| {
                        let inner = self.expr(property, "v", prefix, &format!("{at}.{key}"));
                        entry(key, inner, rest.is_some())
                    })
                    .collect();
                Some(fields(value, prefix, entries, rest))
            }
            SchemaNode::Array { items, .. } => {
                let inner = self.expr(items, "v", prefix, &format!("{at}[]"))?;
                Some(format!("{prefix}items({value}, (v) => {inner})"))
            }
            SchemaNode::AllOf { items, .. } => {
                Some(items.iter().fold(value.to_string(), |current, item| {
                    self.expr(item, &current, prefix, at).unwrap_or(current)
                }))
            }
            SchemaNode::OneOf {
                items,
                discriminator,
                ..
            }
            | SchemaNode::AnyOf {
                items,
                discriminator,
                ..
            } => discriminator
                .as_ref()
                .and_then(|discriminator| self.tagged(items, discriminator, value, prefix, at))
                .or_else(|| self.any(&items.iter().collect::<Vec<_>>(), value, prefix, at)),
            SchemaNode::Enum { .. } | SchemaNode::Unknown { .. } => None,
        }
    }

    fn tagged(
        &self,
        items: &[SchemaNode],
        discriminator: &Discriminator,
        value: &str,
        prefix: &str,
        at: &str,
    ) -> Option<String> {
        let property = discriminator.property_name.as_str();
        let mut members: IndexMap<String, &SchemaNode> = IndexMap::new();
        for item in items.iter().filter(|item| !is_null(item)) {
            let tags = match discriminator.member_tag(item, self.schemas) {
                MemberTag::Narrow(values) => values,
                MemberTag::Free => fixed_values(item, property, self.schemas)?,
                MemberTag::Conflict(_) => continue,
            };
            if tags.is_empty() {
                return None;
            }
            for tag in tags {
                let key = match tag {
                    EnumValue::String(value) => value,
                    other => other.literal(),
                };
                if members.insert(key, item).is_some_and(|other| other != item) {
                    return None;
                }
            }
        }
        let entries: Vec<String> = members
            .iter()
            .filter_map(|(tag, item)| {
                let inner = self.expr(item, "v", prefix, at)?;
                Some(format!("{}: (v) => {inner}", object_key(tag)))
            })
            .collect();
        Some(format!(
            "{prefix}byTag({value}, {}, {{ {} }})",
            quote(property),
            entries.join(", ")
        ))
    }

    fn any(
        &self,
        alternatives: &[&SchemaNode],
        value: &str,
        prefix: &str,
        at: &str,
    ) -> Option<String> {
        let mut distinct: Vec<&SchemaNode> = Vec::new();
        for alternative in alternatives {
            if !is_null(alternative) && !distinct.contains(alternative) {
                distinct.push(alternative);
            }
        }
        if let [only] = distinct.as_slice() {
            return self.expr(only, value, prefix, at);
        }
        if !distinct.iter().any(|schema| self.needs(schema)) {
            return None;
        }
        if distinct
            .iter()
            .any(|schema| schema.any_node(&|node| matches!(node, SchemaNode::Ref { .. })))
        {
            let index = self.need(Needed::Union(distinct.into_iter().cloned().collect()));
            if !prefix.is_empty() {
                self.imported_unions.borrow_mut().insert(index);
            }
            return Some(format!("{prefix}{}({value})", self.union_name(index)));
        }
        self.merged(&distinct, value, prefix, at)
    }

    fn merged<'s>(
        &self,
        alternatives: &[&'s SchemaNode],
        value: &str,
        prefix: &str,
        at: &str,
    ) -> Option<String>
    where
        'a: 's,
    {
        let mut leaves = Leaves::default();
        let mut seen = HashSet::new();
        for alternative in alternatives {
            self.collect(alternative, &mut leaves, &mut seen);
        }
        let mut current = value.to_string();
        if !leaves.objects.is_empty() {
            let keys: IndexSet<&str> = leaves
                .objects
                .iter()
                .flat_map(|object| object.properties.keys().copied())
                .collect();
            let additional: Vec<&SchemaNode> = leaves
                .objects
                .iter()
                .filter_map(|object| object.additional)
                .collect();
            let rest = self.any(&additional, "v", prefix, &format!("{at}[*]"));
            let entries: Vec<String> = keys
                .into_iter()
                .filter_map(|key| {
                    let views: Vec<&SchemaNode> = leaves
                        .objects
                        .iter()
                        .filter_map(|object| {
                            object.properties.get(key).copied().or(object.additional)
                        })
                        .collect();
                    let inner = self.any(&views, "v", prefix, &format!("{at}.{key}"));
                    entry(key, inner, rest.is_some())
                })
                .collect();
            if !entries.is_empty() || rest.is_some() {
                current = fields(&current, prefix, entries, rest);
            }
        }
        if let Some(inner) = self.any(&leaves.arrays, "v", prefix, &format!("{at}[]")) {
            current = format!("{prefix}items({current}, (v) => {inner})");
        }
        if self.agreed(&leaves.strings, &leaves, at) {
            current = format!("{prefix}toDate({current})");
        }
        if self.agreed(&leaves.numbers, &leaves, at) {
            current = format!("{prefix}numberToBigInt({current})");
        }
        (current != value).then_some(current)
    }

    fn agreed(&self, mapped: &[bool], leaves: &Leaves<'_>, at: &str) -> bool {
        if !mapped.contains(&true) {
            return false;
        }
        if leaves.anything || mapped.contains(&false) {
            self.ambiguous.borrow_mut().insert(format!(
                "`{at}` is a Date or bigint in one union member and something else in another, and no discriminator tells them apart, so the client leaves it as JSON.parse returns it"
            ));
            return false;
        }
        true
    }

    fn collect<'s>(
        &self,
        schema: &'s SchemaNode,
        leaves: &mut Leaves<'s>,
        seen: &mut HashSet<&'s str>,
    ) where
        'a: 's,
    {
        match schema {
            SchemaNode::Ref { name } => {
                if seen.insert(name)
                    && let Some(target) = self.schemas.get(name)
                {
                    self.collect(target, leaves, seen);
                    seen.remove(name.as_str());
                }
            }
            SchemaNode::Primitive { primitive, .. } => match primitive {
                PrimitiveKind::String => leaves
                    .strings
                    .push(self.mapping.of(schema) == Some(Mapped::Date)),
                PrimitiveKind::Number | PrimitiveKind::Integer => leaves
                    .numbers
                    .push(self.mapping.of(schema) == Some(Mapped::Bigint)),
                PrimitiveKind::Boolean | PrimitiveKind::Null => {}
            },
            SchemaNode::Enum { values, .. } => {
                for value in values {
                    match value {
                        EnumValue::String(_) => leaves.strings.push(false),
                        EnumValue::Number(_) => leaves.numbers.push(false),
                        EnumValue::Bool(_) | EnumValue::Null => {}
                    }
                }
            }
            SchemaNode::Array { items, .. } => leaves.arrays.push(items),
            SchemaNode::Object { .. } => {
                let mut view = ObjectView::default();
                self.view(schema, &mut view, &mut HashSet::new());
                leaves.objects.push(view);
            }
            SchemaNode::AllOf { items, .. } => {
                let mut view = ObjectView::default();
                if self.view(schema, &mut view, &mut HashSet::new()) {
                    leaves.objects.push(view);
                } else {
                    for item in items {
                        self.collect(item, leaves, seen);
                    }
                }
            }
            SchemaNode::OneOf { items, .. } | SchemaNode::AnyOf { items, .. } => {
                for item in items {
                    self.collect(item, leaves, seen);
                }
            }
            SchemaNode::Unknown { .. } => leaves.anything = true,
        }
    }

    fn view<'s>(
        &self,
        schema: &'s SchemaNode,
        view: &mut ObjectView<'s>,
        seen: &mut HashSet<&'s str>,
    ) -> bool
    where
        'a: 's,
    {
        match schema {
            SchemaNode::Object {
                properties,
                additional_properties,
                ..
            } => {
                for (key, property) in properties {
                    let held = view.properties.entry(key).or_insert(property);
                    if !self.needs(held) {
                        *held = property;
                    }
                }
                view.additional = view.additional.or(additional_properties.as_deref());
                true
            }
            SchemaNode::AllOf { items, .. } => items.iter().all(|item| self.view(item, view, seen)),
            SchemaNode::Ref { name } => {
                !seen.insert(name)
                    || self
                        .schemas
                        .get(name)
                        .is_some_and(|target| self.view(target, view, seen))
            }
            _ => false,
        }
    }

    pub fn operation_reviver(
        &self,
        operation: &OperationNode,
        prefix: &str,
        streams: bool,
    ) -> Option<OperationReviver> {
        let mut branches = Vec::new();
        let mut fallback = None;
        let is_read = |code: &str| !streams || !code.starts_with('2');
        for (code, schema) in &operation.responses {
            if !is_read(code) {
                continue;
            }
            let at = format!("{} {code}", operation.operation_id);
            let Some(expr) = self.expr(schema, "data", prefix, &at) else {
                continue;
            };
            if code == "default" {
                fallback = Some(expr);
            } else if let Some(class) = code.strip_suffix("XX") {
                branches.push(format!("Math.floor(status / 100) === {class} ? {expr}"));
            } else {
                branches.push(format!("status === {code} ? {expr}"));
            }
        }
        if streams && (fallback.is_some() || !branches.is_empty()) {
            branches.insert(0, "status < 300 ? data".to_string());
        }
        let exact = operation
            .responses
            .iter()
            .any(|(code, schema)| is_read(code) && self.holds_bigint(schema));
        let settled = |expr: String| {
            if exact {
                format!("{prefix}settle({expr})")
            } else {
                expr
            }
        };
        let (status, expr) = if branches.is_empty() {
            ("_status", settled(fallback?))
        } else {
            branches.push(fallback.unwrap_or_else(|| "data".into()));
            ("status", settled(format!("({})", branches.join(" : "))))
        };
        Some(OperationReviver {
            reviver: format!("({status}, data) => {expr}"),
            exact,
        })
    }

    fn holds_bigint(&self, schema: &SchemaNode) -> bool {
        schema.reaches(self.schemas, &|node| {
            self.mapping.of(node) == Some(Mapped::Bigint)
        })
    }

    pub fn item_reviver(
        &self,
        schema: &SchemaNode,
        prefix: &str,
        at: &str,
    ) -> Option<OperationReviver> {
        let expr = self.expr(schema, "item", prefix, at)?;
        let exact = self.holds_bigint(schema);
        Some(OperationReviver {
            reviver: if exact {
                format!("(item) => {prefix}settle({expr})")
            } else {
                format!("(item) => {expr}")
            },
            exact,
        })
    }

    pub fn render(&self) -> String {
        let mut out = String::from(HELPERS);
        if self.mapping.integer == IntegerType::Bigint {
            out.push_str(BIGINT_HELPERS);
        }
        let mut written = 0;
        loop {
            let Some(needed) = self.needed.borrow().get(written).cloned() else {
                break;
            };
            let (name, export, body) = match &needed {
                Needed::Schema(name) => (
                    self.function_name(name),
                    "export ",
                    self.schemas.get(name).and_then(|schema| {
                        self.expr(schema, "value", "", &self.naming.schema_type_name(name))
                    }),
                ),
                Needed::Union(alternatives) => {
                    let label: Vec<String> = alternatives
                        .iter()
                        .map(|schema| match schema {
                            SchemaNode::Ref { name } => self.naming.schema_type_name(name),
                            _ => "inline".into(),
                        })
                        .collect();
                    let alternatives: Vec<&SchemaNode> = alternatives.iter().collect();
                    (
                        self.union_name(written),
                        if self.imported_unions.borrow().contains(&written) {
                            "export "
                        } else {
                            ""
                        },
                        self.merged(
                            &alternatives,
                            "value",
                            "",
                            &format!("({})", label.join(" | ")),
                        ),
                    )
                }
            };
            let body = body.unwrap_or_else(|| "value".into());
            let _ = write!(
                out,
                "\n{export}function {name}(value: unknown): unknown {{\n  return {body};\n}}\n"
            );
            written += 1;
        }
        out
    }
}

fn is_null(schema: &&SchemaNode) -> bool {
    matches!(
        schema,
        SchemaNode::Primitive {
            primitive: PrimitiveKind::Null,
            ..
        }
    )
}

fn entry(key: &str, inner: Option<String>, has_rest: bool) -> Option<String> {
    let inner = inner.or_else(|| has_rest.then(|| "v".to_string()))?;
    Some(format!("{}: (v) => {inner}", object_key(key)))
}

fn fields(value: &str, prefix: &str, entries: Vec<String>, rest: Option<String>) -> String {
    let rest = rest
        .map(|inner| format!(", (v) => {inner}"))
        .unwrap_or_default();
    format!(
        "{prefix}fields({value}, {{ {} }}{rest})",
        entries.join(", ")
    )
}
