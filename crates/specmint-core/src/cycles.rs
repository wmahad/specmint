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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RefScope {
    Everywhere,
    OutsideObjects,
    OutsideProperties,
    OutsideArraysAndProperties,
}

pub fn collect_refs(schema: &SchemaNode) -> IndexSet<String> {
    collect_refs_in(schema, RefScope::Everywhere)
}

fn collect_refs_in(schema: &SchemaNode, scope: RefScope) -> IndexSet<String> {
    let mut out = IndexSet::new();
    collect_refs_into(schema, scope, &mut out);
    out
}

fn collect_refs_into(schema: &SchemaNode, scope: RefScope, out: &mut IndexSet<String>) {
    match schema {
        SchemaNode::Ref { name } => {
            out.insert(name.clone());
        }
        SchemaNode::Object { .. } if scope == RefScope::OutsideObjects => {}
        SchemaNode::Object { properties, .. }
            if scope == RefScope::OutsideArraysAndProperties && !properties.is_empty() => {}
        SchemaNode::Array { .. } if scope == RefScope::OutsideArraysAndProperties => {}
        SchemaNode::Object {
            properties,
            additional_properties,
            ..
        } => {
            if scope == RefScope::Everywhere {
                for prop in properties.values() {
                    collect_refs_into(prop, scope, out);
                }
            }
            if let Some(ap) = additional_properties {
                collect_refs_into(ap, scope, out);
            }
        }
        SchemaNode::Array { items, .. } => collect_refs_into(items, scope, out),
        SchemaNode::AllOf { items, .. } if scope == RefScope::OutsideArraysAndProperties => {
            let is_object = |item: &SchemaNode| matches!(item, SchemaNode::Object { .. });
            for merged in items.chunk_by(|left, right| is_object(left) && is_object(right)) {
                let has_properties = merged.iter().any(|item| {
                    matches!(item, SchemaNode::Object { properties, .. } if !properties.is_empty())
                });
                if !has_properties {
                    for item in merged {
                        collect_refs_into(item, scope, out);
                    }
                }
            }
        }
        SchemaNode::AllOf { items, .. }
        | SchemaNode::OneOf { items, .. }
        | SchemaNode::AnyOf { items, .. } => {
            for item in items {
                collect_refs_into(item, scope, out);
            }
        }
        SchemaNode::Enum { .. } | SchemaNode::Primitive { .. } | SchemaNode::Unknown { .. } => {}
    }
}

pub fn build_ref_graph(schemas: &SchemaMap) -> RefGraph {
    ref_graph_in(schemas, RefScope::Everywhere)
}

fn ref_graph_in(schemas: &SchemaMap, scope: RefScope) -> RefGraph {
    schemas
        .iter()
        .map(|(name, schema)| (name.clone(), collect_refs_in(schema, scope)))
        .collect()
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
    circular_without_objects: IndexSet<String>,
    circular_without_properties: IndexSet<String>,
    circular_through_maps: IndexSet<String>,
}

impl<'a> Cycles<'a> {
    pub fn new(schemas: &'a SchemaMap) -> Self {
        let graph = ref_graph_in(schemas, RefScope::Everywhere);
        let circular = find_circular_names(&graph);
        let circular_without_objects =
            find_circular_names(&ref_graph_in(schemas, RefScope::OutsideObjects));
        let mut maps = ref_graph_in(schemas, RefScope::OutsideProperties);
        let circular_without_properties = find_circular_names(&maps);
        maps.retain(|name, _| !circular_without_objects.contains(name));
        Self {
            schemas,
            graph,
            circular,
            circular_without_objects,
            circular_without_properties,
            circular_through_maps: find_circular_names(&maps),
        }
    }

    pub fn is_circular_without_objects(&self, name: &str) -> bool {
        self.circular_without_objects
            .contains(resolve_ref_name(name, self.schemas))
    }

    pub fn is_circular_without_properties(&self, name: &str) -> bool {
        self.circular_without_properties
            .contains(resolve_ref_name(name, self.schemas))
    }

    pub fn needs_type_annotation(&self, name: &str) -> bool {
        self.is_circular_without_objects(name)
            || self
                .circular_through_maps
                .contains(resolve_ref_name(name, self.schemas))
    }

    pub fn schemas(&self) -> &'a SchemaMap {
        self.schemas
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

#[derive(Debug)]
pub struct MapCycles {
    graph: RefGraph,
    circular: IndexSet<String>,
}

impl MapCycles {
    pub fn new(schemas: &SchemaMap, is_interface: impl Fn(&str, &SchemaNode) -> bool) -> Self {
        let mut graph = ref_graph_in(schemas, RefScope::OutsideArraysAndProperties);
        graph.retain(|name, _| !is_interface(name, &schemas[name]));
        let circular = find_circular_names(&graph);
        Self { graph, circular }
    }

    pub fn closes(&self, root: &str, value: &SchemaNode) -> bool {
        self.circular.contains(root)
            && collect_refs_in(value, RefScope::OutsideArraysAndProperties)
                .iter()
                .any(|name| can_reach(&self.graph, name, root))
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
            untyped: false,
            typeless: false,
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
                untyped: false,
                typeless: false,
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

    fn array_of(target: &str) -> SchemaNode {
        SchemaNode::Array {
            items: Box::new(SchemaNode::Ref {
                name: target.into(),
            }),
            length: Default::default(),
            nullable: false,
            description: None,
        }
    }

    fn alias_of(target: &str) -> SchemaNode {
        SchemaNode::Ref {
            name: target.into(),
        }
    }

    #[test]
    fn a_self_array_is_circular_without_objects() {
        let mut schemas = SchemaMap::new();
        schemas.insert("Forest".into(), array_of("Forest"));
        let cycles = Cycles::new(&schemas);
        assert!(cycles.is_circular_without_objects("Forest"));
    }

    #[test]
    fn a_cycle_through_an_object_is_not_circular_without_objects() {
        let mut schemas = SchemaMap::new();
        schemas.insert("Tree".into(), obj_with_ref("woods", "Woods"));
        schemas.insert("Woods".into(), array_of("Tree"));
        schemas.insert("Node".into(), obj_with_ref("child", "Node"));
        let cycles = Cycles::new(&schemas);
        assert!(cycles.is_circular("Tree"));
        assert!(!cycles.is_circular_without_objects("Tree"));
        assert!(!cycles.is_circular_without_objects("Woods"));
        assert!(!cycles.is_circular_without_objects("Node"));
    }

    fn map_of(value: SchemaNode) -> SchemaNode {
        let mut map = obj_with_ref("unused", "Unused");
        if let SchemaNode::Object {
            properties,
            additional_properties,
            ..
        } = &mut map
        {
            properties.clear();
            *additional_properties = Some(Box::new(value));
        }
        map
    }

    #[test]
    fn a_cycle_of_maps_is_circular_without_properties() {
        let mut schemas = SchemaMap::new();
        schemas.insert("A".into(), map_of(alias_of("B")));
        schemas.insert("B".into(), map_of(array_of("A")));
        schemas.insert("C".into(), map_of(alias_of("A")));
        let cycles = Cycles::new(&schemas);
        for (name, circular) in [("A", true), ("B", true), ("C", false)] {
            assert_eq!(cycles.is_circular_without_properties(name), circular);
            assert_eq!(cycles.needs_type_annotation(name), circular);
            assert!(!cycles.is_circular_without_objects(name));
        }
    }

    #[test]
    fn a_map_of_a_component_on_an_array_cycle_needs_no_type_annotation() {
        let mut schemas = SchemaMap::new();
        schemas.insert(
            "Value".into(),
            SchemaNode::AnyOf {
                items: vec![array_of("Value"), alias_of("Values")],
                discriminator: None,
                nullable: false,
            },
        );
        schemas.insert("Values".into(), map_of(alias_of("Value")));
        let cycles = Cycles::new(&schemas);
        assert!(cycles.is_circular_without_properties("Values"));
        assert!(cycles.needs_type_annotation("Value"));
        assert!(!cycles.needs_type_annotation("Values"));
    }

    #[test]
    fn a_map_closes_a_cycle_that_no_array_or_interface_breaks() {
        let mut schemas = SchemaMap::new();
        schemas.insert("A".into(), map_of(alias_of("B")));
        schemas.insert("B".into(), map_of(alias_of("A")));
        schemas.insert("Outside".into(), map_of(alias_of("A")));
        schemas.insert("Listed".into(), map_of(array_of("Listed")));
        let maps = MapCycles::new(&schemas, |_, _| false);
        assert!(maps.closes("A", &alias_of("B")));
        assert!(!maps.closes("A", &alias_of("Listed")));
        assert!(!maps.closes("Outside", &alias_of("A")));
        assert!(!maps.closes("Listed", &array_of("Listed")));
        let maps = MapCycles::new(&schemas, |name, _| name == "B");
        assert!(!maps.closes("A", &alias_of("B")));
    }

    #[test]
    fn a_cycle_of_two_arrays_is_circular_without_objects() {
        let mut schemas = SchemaMap::new();
        schemas.insert("A".into(), array_of("B"));
        schemas.insert("B".into(), array_of("A"));
        schemas.insert("C".into(), array_of("A"));
        let cycles = Cycles::new(&schemas);
        assert!(cycles.is_circular_without_objects("A"));
        assert!(cycles.is_circular_without_objects("B"));
        assert!(!cycles.is_circular_without_objects("C"));
    }

    #[test]
    fn an_alias_of_a_component_on_a_cycle_without_objects_resolves_to_it() {
        let mut schemas = SchemaMap::new();
        schemas.insert("Forest".into(), array_of("Forest"));
        schemas.insert("Grove".into(), alias_of("Forest"));
        schemas.insert("Missing".into(), alias_of("Nowhere"));
        let cycles = Cycles::new(&schemas);
        assert!(cycles.is_circular_without_objects("Grove"));
        assert!(!cycles.is_circular_without_objects("Missing"));
        assert!(!cycles.is_circular_without_objects("Unknown"));
    }
}
