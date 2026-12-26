use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt::Write as _;

use indexmap::IndexSet;
use specmint::adapter::{OperationNode, SchemaMap, SchemaNode};
use specmint::config::TypeMapping;
use specmint::naming::{Naming, object_key};

pub const REVIVERS_FILE: &str = "revivers.ts";
pub const REVIVERS_IMPORT: &str = "specmintRevivers";

const HELPERS: &str = r#"export type Reviver = (value: unknown) => unknown;

export function toDate(value: unknown): unknown {
  if (typeof value !== 'string') return value;
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date;
}

export function toBigInt(value: unknown): unknown {
  if (typeof value === 'number' && Number.isInteger(value)) return BigInt(value);
  if (typeof value === 'string' && /^-?\d+$/.test(value)) return BigInt(value);
  return value;
}

export function fields(value: unknown, revivers: Record<string, Reviver>, rest?: Reviver): unknown {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return value;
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
"#;

pub struct Revivers<'a> {
    schemas: &'a SchemaMap,
    naming: &'a Naming,
    mapping: TypeMapping,
    needed: RefCell<IndexSet<String>>,
}

impl<'a> Revivers<'a> {
    pub fn new(schemas: &'a SchemaMap, naming: &'a Naming, mapping: TypeMapping) -> Self {
        Self {
            schemas,
            naming,
            mapping,
            needed: RefCell::default(),
        }
    }

    fn needs(&self, schema: &SchemaNode, visiting: &mut HashSet<String>) -> bool {
        match schema {
            SchemaNode::Ref { name } => {
                if !visiting.insert(name.clone()) {
                    return false;
                }
                let needs = self
                    .schemas
                    .get(name)
                    .is_some_and(|target| self.needs(target, visiting));
                visiting.remove(name);
                needs
            }
            SchemaNode::Primitive {
                primitive, format, ..
            } => {
                self.mapping.is_date(*primitive, format.as_deref())
                    || self.mapping.is_bigint(*primitive, format.as_deref())
            }
            SchemaNode::Object {
                properties,
                additional_properties,
                ..
            } => {
                properties.values().any(|p| self.needs(p, visiting))
                    || additional_properties
                        .as_deref()
                        .is_some_and(|a| self.needs(a, visiting))
            }
            SchemaNode::Array { items, .. } => self.needs(items, visiting),
            SchemaNode::AllOf { items, .. }
            | SchemaNode::OneOf { items, .. }
            | SchemaNode::AnyOf { items, .. } => items.iter().any(|i| self.needs(i, visiting)),
            SchemaNode::Enum { .. } | SchemaNode::Unknown { .. } => false,
        }
    }

    fn function_name(&self, schema_name: &str) -> String {
        format!("revive{}", self.naming.schema_type_name(schema_name))
    }

    pub fn expr(&self, schema: &SchemaNode, value: &str, prefix: &str) -> Option<String> {
        if !self.needs(schema, &mut HashSet::new()) {
            return None;
        }
        Some(match schema {
            SchemaNode::Ref { name } => {
                self.needed.borrow_mut().insert(name.clone());
                format!("{prefix}{}({value})", self.function_name(name))
            }
            SchemaNode::Primitive {
                primitive, format, ..
            } if self.mapping.is_date(*primitive, format.as_deref()) => {
                format!("{prefix}toDate({value})")
            }
            SchemaNode::Primitive { .. } => format!("{prefix}toBigInt({value})"),
            SchemaNode::Object {
                properties,
                additional_properties,
                ..
            } => {
                let entries: Vec<String> = properties
                    .iter()
                    .filter_map(|(key, property)| {
                        let inner = self.expr(property, "v", prefix)?;
                        Some(format!("{}: (v) => {inner}", object_key(key)))
                    })
                    .collect();
                let rest = additional_properties
                    .as_deref()
                    .and_then(|additional| self.expr(additional, "v", prefix))
                    .map(|inner| format!(", (v) => {inner}"))
                    .unwrap_or_default();
                format!(
                    "{prefix}fields({value}, {{ {} }}{rest})",
                    entries.join(", ")
                )
            }
            SchemaNode::Array { items, .. } => {
                let inner = self.expr(items, "v", prefix)?;
                format!("{prefix}items({value}, (v) => {inner})")
            }
            SchemaNode::AllOf { items, .. }
            | SchemaNode::OneOf { items, .. }
            | SchemaNode::AnyOf { items, .. } => items
                .iter()
                .fold(value.to_string(), |current, item| {
                    self.expr(item, &current, prefix).unwrap_or(current)
                }),
            SchemaNode::Enum { .. } | SchemaNode::Unknown { .. } => return None,
        })
    }

    pub fn operation_reviver(&self, operation: &OperationNode, prefix: &str) -> Option<String> {
        let mut branches = Vec::new();
        let mut fallback = None;
        for (code, schema) in &operation.responses {
            let Some(expr) = self.expr(schema, "data", prefix) else {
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
        if branches.is_empty() {
            return fallback.map(|expr| format!("(_status, data) => {expr}"));
        }
        branches.push(fallback.unwrap_or_else(|| "data".into()));
        Some(format!("(status, data) => ({})", branches.join(" : ")))
    }

    pub fn render(&self) -> String {
        let mut out = String::from(HELPERS);
        let mut written: HashSet<String> = HashSet::new();
        loop {
            let pending: Vec<String> = self
                .needed
                .borrow()
                .iter()
                .filter(|name| !written.contains(*name))
                .cloned()
                .collect();
            if pending.is_empty() {
                break;
            }
            for name in pending {
                let body = self
                    .schemas
                    .get(&name)
                    .and_then(|schema| self.expr(schema, "value", ""))
                    .unwrap_or_else(|| "value".into());
                let _ = write!(
                    out,
                    "\nexport function {}(value: unknown): unknown {{\n  return {body};\n}}\n",
                    self.function_name(&name)
                );
                written.insert(name);
            }
        }
        out
    }
}
