use serde_json::{Map, Value};

#[derive(Clone, Copy)]
pub(super) enum Scope<'a> {
    Document,
    Components,
    Node,
    Link,
    NameMap {
        kind: &'static str,
        extensible: bool,
    },
    Example,
    Data(&'static str),
    Extension(&'a str),
    ExtensionExamples(&'a str),
    ExtensionExample(&'a str),
}

const NAME_MAPS: [&str; 17] = [
    "properties",
    "patternProperties",
    "schemas",
    "responses",
    "parameters",
    "examples",
    "requestBodies",
    "headers",
    "securitySchemes",
    "links",
    "callbacks",
    "content",
    "paths",
    "encoding",
    "definitions",
    "$defs",
    "dependentSchemas",
];

impl<'a> Scope<'a> {
    pub(super) fn field(self, name: &'a str, child: &Value) -> Self {
        match self {
            Scope::Data(_) => self,
            Scope::Extension(extension) => match data_kind(name, child) {
                Some(kind) => Scope::Data(kind),
                None if name == "examples" && child.is_object() => {
                    Scope::ExtensionExamples(extension)
                }
                None => self,
            },
            Scope::ExtensionExamples(extension) => Scope::ExtensionExample(extension),
            Scope::ExtensionExample(_) | Scope::Example if name == "value" => {
                Scope::Data("example data")
            }
            Scope::ExtensionExample(extension) => Scope::Extension(extension),
            Scope::NameMap { extensible, .. } if extensible && name.starts_with("x-") => {
                Scope::Extension(name)
            }
            Scope::NameMap { kind, .. } => match kind {
                "examples" => Scope::Example,
                "links" => Scope::Link,
                _ => Scope::Node,
            },
            Scope::Link if matches!(name, "parameters" | "requestBody") => {
                Scope::Data("a link value")
            }
            Scope::Document if name == "components" => Scope::Components,
            Scope::Document | Scope::Components | Scope::Node | Scope::Link | Scope::Example => {
                if let Some(kind) = data_kind(name, child) {
                    return Scope::Data(kind);
                }
                if name.starts_with("x-") {
                    return Scope::Extension(name);
                }
                let holds_components = matches!(self, Scope::Document | Scope::Components);
                NAME_MAPS
                    .into_iter()
                    .find(|kind| *kind == name && child.is_object())
                    .map_or(Scope::Node, |kind| Scope::NameMap {
                        kind,
                        extensible: kind == "paths" || (kind == "responses" && !holds_components),
                    })
            }
        }
    }

    pub(super) fn entry(self) -> Self {
        match self {
            Scope::Data(_) | Scope::Extension(_) => self,
            Scope::ExtensionExamples(extension) | Scope::ExtensionExample(extension) => {
                Scope::Extension(extension)
            }
            _ => Scope::Node,
        }
    }

    pub(super) fn is_node(self) -> bool {
        matches!(
            self,
            Scope::Document | Scope::Components | Scope::Node | Scope::Link
        )
    }

    pub(super) fn holds_schema_at(self, name: &str) -> bool {
        match self {
            Scope::NameMap { kind, .. } => matches!(
                kind,
                "schemas" | "properties" | "patternProperties" | "definitions" | "$defs"
            ),
            _ => {
                self.is_node()
                    && matches!(
                        name,
                        "schema" | "items" | "additionalProperties" | "oneOf" | "anyOf"
                    )
            }
        }
    }

    pub(super) fn reaches_schemas(self) -> bool {
        self.is_node() || matches!(self, Scope::NameMap { kind, .. } if kind != "examples")
    }
}

fn data_kind(name: &str, child: &Value) -> Option<&'static str> {
    match name {
        "example" => Some("example data"),
        "examples" if child.is_array() => Some("example data"),
        "default" => Some("a default value"),
        "enum" => Some("an enum value"),
        "const" => Some("a const value"),
        _ => None,
    }
}

pub(super) fn rewrite_nodes<'a, F>(value: &'a mut Value, scope: Scope<'a>, rewrite: &mut F)
where
    F: FnMut(&mut Map<String, Value>),
{
    if !scope.reaches_schemas() {
        return;
    }
    match value {
        Value::Object(map) => {
            if scope.is_node() {
                rewrite(map);
            }
            for (name, child) in map.iter_mut() {
                let child_scope = scope.field(name, child);
                rewrite_nodes(child, child_scope, rewrite);
            }
        }
        Value::Array(items) => {
            for child in items {
                rewrite_nodes(child, scope.entry(), rewrite);
            }
        }
        _ => {}
    }
}
