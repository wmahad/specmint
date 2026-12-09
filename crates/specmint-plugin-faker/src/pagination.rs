use std::collections::HashSet;

use specmint::adapter::{PrimitiveKind, SchemaMap, SchemaNode};
use specmint::cycles::resolve_ref_name;

use crate::faker_expr::quoted_key;
use crate::names::{PaginationField, pagination_field};

const MAX_DEPTH: usize = 3;
const MIN_DISTINCT_FIELDS: usize = 2;

#[derive(Debug, Default)]
pub struct Pagination {
    list: Vec<String>,
    count: Vec<Vec<String>>,
    page: Vec<Vec<String>>,
    pages: Vec<Vec<String>>,
    page_size: Vec<Vec<String>>,
    offset: Vec<Vec<String>>,
    found: HashSet<PaginationField>,
}

impl Pagination {
    pub fn detect(schema: &SchemaNode, schemas: &SchemaMap) -> Option<Self> {
        let mut seen = HashSet::new();
        let properties = object_properties(schema, schemas, &mut seen);
        let mut lists = properties
            .iter()
            .filter(|(_, prop)| matches!(resolve(prop, schemas), SchemaNode::Array { .. }));
        let (list, _) = lists.next()?;
        if lists.next().is_some() {
            return None;
        }
        let mut pagination = Self {
            list: vec![list.to_string()],
            ..Self::default()
        };
        for (name, prop) in &properties {
            if name != list {
                pagination.collect(vec![name.to_string()], prop, schemas, &mut seen.clone());
            }
        }
        (pagination.found.len() >= MIN_DISTINCT_FIELDS).then_some(pagination)
    }

    fn collect<'a>(
        &mut self,
        path: Vec<String>,
        schema: &'a SchemaNode,
        schemas: &'a SchemaMap,
        seen: &mut HashSet<&'a str>,
    ) {
        match resolve(schema, schemas) {
            SchemaNode::Primitive { primitive, .. } => {
                let Some(field) = path.last().and_then(|name| pagination_field(name)) else {
                    return;
                };
                let numeric = matches!(primitive, PrimitiveKind::Integer | PrimitiveKind::Number);
                let target = match field {
                    PaginationField::Count if numeric => &mut self.count,
                    PaginationField::Page if numeric => &mut self.page,
                    PaginationField::Pages if numeric => &mut self.pages,
                    PaginationField::PageSize if numeric => &mut self.page_size,
                    PaginationField::Offset if numeric => &mut self.offset,
                    PaginationField::Next | PaginationField::Previous => {
                        self.found.insert(field);
                        return;
                    }
                    _ => return,
                };
                self.found.insert(field);
                target.push(path);
            }
            object if path.len() < MAX_DEPTH => {
                let mut ancestors = seen.clone();
                for (name, prop) in object_properties(object, schemas, &mut ancestors) {
                    let mut child = path.clone();
                    child.push(name.to_string());
                    self.collect(child, prop, schemas, &mut ancestors.clone());
                }
            }
            _ => {}
        }
    }

    pub fn literal(&self) -> String {
        let path = |path: &Vec<String>| {
            let keys: Vec<String> = path.iter().map(|key| quoted_key(key)).collect();
            format!("[{}]", keys.join(", "))
        };
        let paths = |paths: &Vec<Vec<String>>| {
            let items: Vec<String> = paths.iter().map(path).collect();
            format!("[{}]", items.join(", "))
        };
        format!(
            "{{ list: {}, count: {}, page: {}, pages: {}, pageSize: {}, offset: {} }}",
            path(&self.list),
            paths(&self.count),
            paths(&self.page),
            paths(&self.pages),
            paths(&self.page_size),
            paths(&self.offset),
        )
    }
}

fn resolve<'a>(schema: &'a SchemaNode, schemas: &'a SchemaMap) -> &'a SchemaNode {
    match schema {
        SchemaNode::Ref { name } => schemas
            .get(resolve_ref_name(name, schemas))
            .unwrap_or(schema),
        _ => schema,
    }
}

fn object_properties<'a>(
    schema: &'a SchemaNode,
    schemas: &'a SchemaMap,
    seen: &mut HashSet<&'a str>,
) -> Vec<(&'a str, &'a SchemaNode)> {
    match schema {
        SchemaNode::Ref { name } => {
            let name = resolve_ref_name(name, schemas);
            match schemas.get(name) {
                Some(target) if seen.insert(name) => object_properties(target, schemas, seen),
                _ => Vec::new(),
            }
        }
        SchemaNode::Object { properties, .. } => properties
            .iter()
            .map(|(name, prop)| (name.as_str(), prop))
            .collect(),
        SchemaNode::AllOf { items, .. } => items
            .iter()
            .flat_map(|item| object_properties(item, schemas, seen))
            .collect(),
        _ => Vec::new(),
    }
}
