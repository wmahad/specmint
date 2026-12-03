use indexmap::{IndexMap, IndexSet};
use petgraph::algo::{has_path_connecting, tarjan_scc};
use petgraph::graphmap::DiGraphMap;

use crate::adapter::{SchemaMap, SchemaNode};

pub type RefGraph = IndexMap<String, IndexSet<String>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CycleKind {
    None,
    SelfRef,
    Mutual,
}

pub fn collect_refs(schema: &SchemaNode) -> IndexSet<String> {
    let mut out = IndexSet::new();
    collect_refs_into(schema, &mut out);
    out
}

fn collect_refs_into(schema: &SchemaNode, out: &mut IndexSet<String>) {
    match schema {
        SchemaNode::Ref { name } => {
            out.insert(name.clone());
        }
        SchemaNode::Object {
            properties,
            additional_properties,
            ..
        } => {
            for prop in properties.values() {
                collect_refs_into(prop, out);
            }
            if let Some(ap) = additional_properties {
                collect_refs_into(ap, out);
            }
        }
        SchemaNode::Array { items, .. } => collect_refs_into(items, out),
        SchemaNode::AllOf { items, .. }
        | SchemaNode::OneOf { items, .. }
        | SchemaNode::AnyOf { items, .. } => {
            for item in items {
                collect_refs_into(item, out);
            }
        }
        SchemaNode::Enum { .. } | SchemaNode::Primitive { .. } | SchemaNode::Unknown { .. } => {}
    }
}

pub fn build_ref_graph(schemas: &SchemaMap) -> RefGraph {
    let mut graph = RefGraph::new();
    for (name, schema) in schemas {
        graph.insert(name.clone(), collect_refs(schema));
    }
    graph
}

fn as_digraph(graph: &RefGraph) -> DiGraphMap<&str, ()> {
    let mut g = DiGraphMap::new();
    for (from, edges) in graph {
        g.add_node(from.as_str());
        for to in edges {
            g.add_edge(from.as_str(), to.as_str(), ());
        }
    }
    g
}

pub fn find_circular_names(graph: &RefGraph) -> IndexSet<String> {
    let g = as_digraph(graph);
    let mut circular = IndexSet::new();
    for scc in tarjan_scc(&g) {
        if scc.len() > 1 {
            for name in scc {
                circular.insert(name.to_string());
            }
        } else if let Some(name) = scc.first()
            && g.contains_edge(*name, *name)
        {
            circular.insert((*name).to_string());
        }
    }
    circular
}

pub fn can_reach(graph: &RefGraph, from: &str, to: &str) -> bool {
    if from == to {
        return true;
    }
    has_path_connecting(&as_digraph(graph), from, to, None)
}

pub fn resolve_ref_name<'a>(name: &'a str, schemas: &'a SchemaMap) -> &'a str {
    let mut current = name;
    let mut guard = 0;
    while let Some(SchemaNode::Ref { name: next }) = schemas.get(current) {
        current = next.as_str();
        guard += 1;
        if guard > 32 {
            break;
        }
    }
    current
}

#[derive(Debug)]
pub struct Cycles<'a> {
    schemas: &'a SchemaMap,
    graph: RefGraph,
    circular: IndexSet<String>,
}

impl<'a> Cycles<'a> {
    pub fn new(schemas: &'a SchemaMap) -> Self {
        let graph = build_ref_graph(schemas);
        let circular = find_circular_names(&graph);
        Self {
            schemas,
            graph,
            circular,
        }
    }

    pub fn is_circular(&self, name: &str) -> bool {
        self.circular.contains(resolve_ref_name(name, self.schemas))
    }

    pub fn resolved_schema(&self, name: &str) -> Option<(&'a str, &'a SchemaNode)> {
        let resolved = resolve_ref_name(name, self.schemas);
        self.schemas
            .get_key_value(resolved)
            .map(|(k, v)| (k.as_str(), v))
    }

    pub fn property_kind(&self, root: &str, prop_schema: &SchemaNode) -> CycleKind {
        property_cycle_kind(root, prop_schema, self.schemas, &self.graph, &self.circular)
    }
}

fn property_cycle_kind(
    root: &str,
    prop_schema: &SchemaNode,
    schemas: &SchemaMap,
    graph: &RefGraph,
    circular: &IndexSet<String>,
) -> CycleKind {
    let refs = collect_refs(prop_schema);
    if refs.is_empty() {
        return CycleKind::None;
    }

    let mut saw_mutual = false;
    for name in &refs {
        let resolved = resolve_ref_name(name, schemas);
        if resolved == root {
            return CycleKind::SelfRef;
        }
        if circular.contains(resolved) && can_reach(graph, resolved, root) {
            saw_mutual = true;
        }
    }
    if saw_mutual {
        CycleKind::Mutual
    } else {
        CycleKind::None
    }
}

pub fn schema_is_array(schema: &SchemaNode) -> bool {
    match schema {
        SchemaNode::Array { .. } => true,
        SchemaNode::AllOf { items, .. } => items.len() == 1 && schema_is_array(&items[0]),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::SchemaNode;
    use indexmap::IndexMap;

    fn obj_with_ref(prop: &str, target: &str) -> SchemaNode {
        let mut properties = IndexMap::new();
        properties.insert(
            prop.into(),
            SchemaNode::Ref {
                name: target.into(),
            },
        );
        SchemaNode::Object {
            properties,
            required: vec![],
            readonly_properties: vec![],
            writeonly_properties: vec![],
            additional_properties: None,
            nullable: false,
            description: None,
        }
    }

    #[test]
    fn detects_mutual_cycle() {
        let mut schemas = SchemaMap::new();
        schemas.insert("A".into(), obj_with_ref("b", "B"));
        schemas.insert("B".into(), obj_with_ref("a", "A"));
        let cycles = Cycles::new(&schemas);
        assert!(cycles.circular.contains("A"));
        assert!(cycles.circular.contains("B"));
        let b_prop = match schemas.get("A").unwrap() {
            SchemaNode::Object { properties, .. } => properties.get("b").unwrap(),
            _ => panic!(),
        };
        assert_eq!(cycles.property_kind("A", b_prop), CycleKind::Mutual);
    }

    #[test]
    fn detects_self_ref() {
        let mut schemas = SchemaMap::new();
        schemas.insert("Node".into(), obj_with_ref("child", "Node"));
        let cycles = Cycles::new(&schemas);
        assert!(cycles.circular.contains("Node"));
        let child = match schemas.get("Node").unwrap() {
            SchemaNode::Object { properties, .. } => properties.get("child").unwrap(),
            _ => panic!(),
        };
        assert_eq!(cycles.property_kind("Node", child), CycleKind::SelfRef);
    }

    #[test]
    fn acyclic_chain_is_not_circular() {
        let mut schemas = SchemaMap::new();
        schemas.insert("Org".into(), obj_with_ref("product", "Product"));
        schemas.insert("Product".into(), obj_with_ref("country", "Country"));
        schemas.insert(
            "Country".into(),
            SchemaNode::Object {
                properties: IndexMap::new(),
                required: vec![],
                readonly_properties: vec![],
                writeonly_properties: vec![],
                additional_properties: None,
                nullable: false,
                description: None,
            },
        );
        let cycles = Cycles::new(&schemas);
        assert!(cycles.circular.is_empty());
        let product = match schemas.get("Org").unwrap() {
            SchemaNode::Object { properties, .. } => properties.get("product").unwrap(),
            _ => panic!(),
        };
        assert_eq!(cycles.property_kind("Org", product), CycleKind::None);
    }
}
