use std::collections::{BTreeMap, HashMap};

use indexmap::{IndexMap, IndexSet};

use crate::config::OutputConfig;
use crate::write::file_key;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Value,
    Type,
}

impl Kind {
    fn exported(type_only: bool, otherwise: Kind) -> Kind {
        if type_only { Kind::Type } else { otherwise }
    }

    fn or(self, other: Kind) -> Kind {
        if self == Kind::Value || other == Kind::Value {
            Kind::Value
        } else {
            Kind::Type
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    pub kind: Kind,
    pub origin: String,
}

pub type Names = IndexMap<String, Export>;

struct ListItem {
    imported: String,
    exported: String,
    type_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listing {
    Names(Names),
    Unlistable(String),
}

#[derive(Debug, Clone)]
enum Item {
    Local {
        name: String,
        kind: Kind,
    },
    Named {
        exported: String,
        imported: String,
        from: Option<String>,
        type_only: bool,
    },
    Star {
        from: String,
    },
    StarAs {
        name: String,
        from: String,
    },
    Default,
}

#[derive(Debug, Clone)]
enum Local {
    Declared(Kind),
    Imported {
        imported: String,
        from: String,
        type_only: bool,
    },
}

#[derive(Debug, Clone, Default)]
struct Module {
    items: Vec<Item>,
    locals: HashMap<String, Local>,
}

impl Module {
    fn parse(contents: &str) -> Self {
        let mut module = Module::default();
        let mut lines = contents.lines();
        while let Some(line) = lines.next() {
            let mut statement = line.to_string();
            let opens_list = (line.starts_with("export ") || line.starts_with("import "))
                && line.contains('{')
                && !line[line.find('{').unwrap_or_default()..].contains('}');
            if opens_list {
                for next in lines.by_ref() {
                    statement.push(' ');
                    statement.push_str(next.trim());
                    if next.contains('}') {
                        break;
                    }
                }
            }
            module.read(&statement);
        }
        module
    }

    fn read(&mut self, statement: &str) {
        if let Some(rest) = statement.strip_prefix("export ") {
            self.read_export(rest.trim_start());
        } else if let Some(rest) = statement.strip_prefix("import ") {
            self.read_import(rest.trim_start());
        } else if let Some((name, kind)) = declaration(statement) {
            self.declare(name, kind);
        }
    }

    fn declare(&mut self, name: String, kind: Kind) {
        let kind = match self.locals.get(&name) {
            Some(Local::Declared(existing)) => existing.or(kind),
            _ => kind,
        };
        self.locals.insert(name, Local::Declared(kind));
    }

    fn read_export(&mut self, rest: &str) {
        if let Some(after) = rest.strip_prefix("* as ") {
            if let (Some(name), Some(from)) = (identifier(after), specifier(after)) {
                self.items.push(Item::StarAs { name, from });
            }
        } else if rest.starts_with('*') {
            if let Some(from) = specifier(rest) {
                self.items.push(Item::Star { from });
            }
        } else if let Some(list) = type_list(rest) {
            self.read_list(list, true);
        } else if rest.starts_with('{') {
            self.read_list(rest, false);
        } else if rest.starts_with("default") {
            self.items.push(Item::Default);
        } else if let Some(after) = rest.strip_prefix("import ") {
            if let Some(name) = identifier(after) {
                self.declare(name.clone(), Kind::Value);
                self.items.push(Item::Local {
                    name,
                    kind: Kind::Value,
                });
            }
        } else if let Some((name, kind)) = declaration(rest) {
            self.declare(name.clone(), kind);
            self.items.push(Item::Local { name, kind });
        }
    }

    fn read_list(&mut self, statement: &str, type_only: bool) {
        let from = statement
            .split_once('}')
            .and_then(|(_, after)| after.contains("from").then(|| specifier(after)))
            .flatten();
        for item in list_items(statement) {
            self.items.push(Item::Named {
                exported: item.exported,
                imported: item.imported,
                from: from.clone(),
                type_only: type_only || item.type_only,
            });
        }
    }

    fn read_import(&mut self, rest: &str) {
        let (type_only, rest) = match type_list(rest) {
            Some(list) => (true, list),
            None => (false, rest),
        };
        let Some(from) = specifier(rest) else {
            return;
        };
        if let Some(after) = rest.strip_prefix("* as ") {
            if let Some(name) = identifier(after) {
                self.locals.insert(name, Local::Declared(Kind::Value));
            }
            return;
        }
        if !rest.starts_with('{') {
            if let Some(name) = identifier(rest) {
                self.locals.insert(name, Local::Declared(Kind::Value));
            }
            if !rest.contains('{') {
                return;
            }
        }
        for item in list_items(rest) {
            self.locals.insert(
                item.exported,
                Local::Imported {
                    imported: item.imported,
                    from: from.clone(),
                    type_only: type_only || item.type_only,
                },
            );
        }
    }
}

fn type_list(rest: &str) -> Option<&str> {
    let after = rest.strip_prefix("type")?.trim_start();
    after.starts_with('{').then_some(after)
}

fn list_items(statement: &str) -> Vec<ListItem> {
    let Some(open) = statement.find('{') else {
        return Vec::new();
    };
    let inner = &statement[open + 1..];
    let inner = inner.split('}').next().unwrap_or_default();
    inner
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .filter_map(|item| {
            let (type_only, item) = match item.strip_prefix("type ") {
                Some(rest) => (true, rest.trim()),
                None => (false, item),
            };
            let (imported, exported) = match item.split_once(" as ") {
                Some((imported, exported)) => (imported.trim(), exported.trim()),
                None => (item, item),
            };
            Some(ListItem {
                imported: identifier(imported)?,
                exported: identifier(exported)?,
                type_only,
            })
        })
        .collect()
}

fn declaration(statement: &str) -> Option<(String, Kind)> {
    let mut rest = statement.trim_start();
    loop {
        let stripped = ["declare ", "abstract ", "async "]
            .iter()
            .find_map(|modifier| rest.strip_prefix(modifier));
        match stripped {
            Some(after) => rest = after.trim_start(),
            None => break,
        }
    }
    let mut words = rest.split_whitespace();
    let keyword = words.next()?;
    let (kind, name) = match keyword {
        "type" | "interface" => (Kind::Type, words.next()?),
        "const" => match words.next()? {
            "enum" => (Kind::Value, words.next()?),
            name => (Kind::Value, name),
        },
        "let" | "var" | "enum" | "class" | "namespace" | "module" | "function" => {
            (Kind::Value, words.next()?)
        }
        "function*" => (Kind::Value, words.next()?),
        _ => return None,
    };
    let name = name.strip_prefix('*').unwrap_or(name);
    Some((identifier(name)?, kind))
}

fn identifier(text: &str) -> Option<String> {
    let name: String = text
        .trim_start()
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
        .collect();
    (!name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit())).then_some(name)
}

fn specifier(statement: &str) -> Option<String> {
    let at = statement.rfind("from")?;
    let after = statement[at + 4..].trim_start();
    let quote = after.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    let body = &after[1..];
    let end = body.find(quote)?;
    Some(body[..end].to_string())
}

pub struct Resolver<'a> {
    output: &'a OutputConfig,
    files: BTreeMap<String, String>,
    paths: HashMap<String, String>,
    modules: HashMap<String, Module>,
    listings: HashMap<String, Listing>,
    warnings: IndexSet<String>,
}

impl<'a> Resolver<'a> {
    pub fn new(output: &'a OutputConfig, files: BTreeMap<String, String>) -> Self {
        let paths = files
            .keys()
            .map(|path| (file_key(output, path), path.clone()))
            .collect();
        Self {
            output,
            files,
            paths,
            modules: HashMap::new(),
            listings: HashMap::new(),
            warnings: IndexSet::new(),
        }
    }

    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings).into_iter().collect()
    }

    pub fn add(&mut self, path: String, contents: String) {
        self.modules.remove(&path);
        self.listings.clear();
        self.paths
            .insert(file_key(self.output, &path), path.clone());
        self.files.insert(path, contents);
    }

    pub fn has_default(&mut self, path: &str) -> bool {
        self.module(path).items.iter().any(|item| match item {
            Item::Default => true,
            Item::Named { exported, .. } => exported == "default",
            _ => false,
        })
    }

    pub fn list(&mut self, path: &str) -> Listing {
        self.list_inner(path, &mut IndexSet::new())
    }

    fn module(&mut self, path: &str) -> &Module {
        if !self.modules.contains_key(path) {
            let module = Module::parse(self.files.get(path).map_or("", String::as_str));
            self.modules.insert(path.to_string(), module);
        }
        &self.modules[path]
    }

    fn resolve(&self, from_file: &str, specifier: &str) -> Option<String> {
        if !specifier.starts_with("./") && !specifier.starts_with("../") {
            return None;
        }
        let joined = match from_file.rsplit_once('/') {
            Some((folder, _)) => format!("{folder}/{specifier}"),
            None => specifier.to_string(),
        };
        let bare = |endings: [&str; 2]| {
            endings
                .iter()
                .find_map(|ending| joined.strip_suffix(ending))
        };
        let candidates = match bare([".mts", ".mjs"]) {
            Some(bare) => vec![format!("{bare}.mts")],
            None => {
                let bare = bare([".ts", ".js"]).unwrap_or(&joined);
                vec![
                    format!("{bare}.ts"),
                    joined.clone(),
                    format!("{bare}/index.ts"),
                ]
            }
        };
        candidates
            .iter()
            .find_map(|path| self.paths.get(&file_key(self.output, path)))
            .cloned()
    }

    fn list_inner(&mut self, path: &str, visiting: &mut IndexSet<String>) -> Listing {
        if let Some(listing) = self.listings.get(path) {
            return listing.clone();
        }
        if !visiting.insert(path.to_string()) {
            return Listing::Names(Names::new());
        }
        let module = self.module(path).clone();
        let mut explicit = Names::new();
        let mut stars: Vec<Names> = Vec::new();
        for item in &module.items {
            match item {
                Item::Local { name, kind } => {
                    let kind = match explicit.get(name) {
                        Some(existing) => existing.kind.or(*kind),
                        None => *kind,
                    };
                    explicit.insert(
                        name.clone(),
                        Export {
                            kind,
                            origin: path.to_string(),
                        },
                    );
                }
                Item::Default => {}
                Item::StarAs { name, from } => {
                    let origin = self
                        .resolve(path, from)
                        .unwrap_or_else(|| format!("{path}#{name}"));
                    explicit.insert(
                        name.clone(),
                        Export {
                            kind: Kind::Value,
                            origin,
                        },
                    );
                }
                Item::Named {
                    exported,
                    imported,
                    from,
                    type_only,
                } => {
                    let export = match (from, module.locals.get(imported)) {
                        (Some(from), _) => self.through(path, from, imported, *type_only, visiting),
                        (
                            None,
                            Some(Local::Imported {
                                imported: original,
                                from,
                                type_only: imported_as_type,
                            }),
                        ) => self.through(
                            path,
                            from,
                            original,
                            *type_only || *imported_as_type,
                            visiting,
                        ),
                        (None, Some(Local::Declared(kind))) => Export {
                            kind: Kind::exported(*type_only, *kind),
                            origin: path.to_string(),
                        },
                        (None, None) => Export {
                            kind: Kind::exported(*type_only, Kind::Value),
                            origin: path.to_string(),
                        },
                    };
                    explicit.insert(exported.clone(), export);
                }
                Item::Star { from } => {
                    let Some(target) = self.resolve(path, from) else {
                        visiting.shift_remove(path);
                        let listing = Listing::Unlistable(from.clone());
                        self.listings.insert(path.to_string(), listing.clone());
                        return listing;
                    };
                    match self.list_inner(&target, visiting) {
                        Listing::Names(names) => stars.push(names),
                        unlistable @ Listing::Unlistable(_) => {
                            visiting.shift_remove(path);
                            self.listings.insert(path.to_string(), unlistable.clone());
                            return unlistable;
                        }
                    }
                }
            }
        }
        let mut from_stars = Names::new();
        let mut ambiguous: IndexMap<String, (String, String)> = IndexMap::new();
        for names in stars {
            for (name, export) in names {
                if name == "default" || explicit.contains_key(&name) {
                    continue;
                }
                match from_stars.get(&name) {
                    Some(existing) if existing.origin != export.origin => {
                        ambiguous
                            .entry(name)
                            .or_insert((existing.origin.clone(), export.origin));
                    }
                    Some(_) => {}
                    None => {
                        from_stars.insert(name, export);
                    }
                }
            }
        }
        for (name, (first, second)) in ambiguous {
            from_stars.shift_remove(&name);
            self.warnings.insert(format!(
                "{path} re-exports `{name}` from both {first} and {second} with `export *`, so it exports neither and barrels leave `{name}` out"
            ));
        }
        explicit.extend(from_stars);
        visiting.shift_remove(path);
        let listing = Listing::Names(explicit);
        self.listings.insert(path.to_string(), listing.clone());
        listing
    }

    fn through(
        &mut self,
        path: &str,
        from: &str,
        imported: &str,
        type_only: bool,
        visiting: &mut IndexSet<String>,
    ) -> Export {
        let fallback_kind = Kind::exported(type_only, Kind::Value);
        let Some(target) = self.resolve(path, from) else {
            return Export {
                kind: fallback_kind,
                origin: path.to_string(),
            };
        };
        let found = match self.list_inner(&target, visiting) {
            Listing::Names(names) => names.get(imported).cloned(),
            Listing::Unlistable(_) => None,
        };
        match found {
            Some(export) => Export {
                kind: Kind::exported(type_only, export.kind),
                origin: export.origin,
            },
            None => Export {
                kind: fallback_kind,
                origin: target,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(files: &[(&str, &str)], path: &str) -> Vec<(String, Kind, String)> {
        let output = OutputConfig::new("gen");
        let mut resolver = Resolver::new(
            &output,
            files
                .iter()
                .map(|(path, contents)| (path.to_string(), contents.to_string()))
                .collect(),
        );
        match resolver.list(path) {
            Listing::Names(names) => names
                .into_iter()
                .map(|(name, export)| (name, export.kind, export.origin))
                .collect(),
            Listing::Unlistable(from) => panic!("unlistable {from}"),
        }
    }

    fn names(files: &[(&str, &str)], path: &str) -> Vec<(String, Kind)> {
        listing(files, path)
            .into_iter()
            .map(|(name, kind, _)| (name, kind))
            .collect()
    }

    fn v(name: &str) -> (String, Kind) {
        (name.to_string(), Kind::Value)
    }

    fn t(name: &str) -> (String, Kind) {
        (name.to_string(), Kind::Type)
    }

    #[test]
    fn declarations_are_values_or_types_by_their_keyword() {
        let source = "export type A = string;\nexport interface B {\n  x: A;\n}\nexport const c = 1;\nexport function d<T>(value: T) {\n  return value;\n}\nexport async function e() {}\nexport class F {}\nexport enum G { X }\nexport const enum H { Y }\nexport declare const i: number;\nexport abstract class J {}\n";
        assert_eq!(
            names(&[("a.ts", source)], "a.ts"),
            [
                t("A"),
                t("B"),
                v("c"),
                v("d"),
                v("e"),
                v("F"),
                v("G"),
                v("H"),
                v("i"),
                v("J")
            ]
        );
    }

    #[test]
    fn a_name_declared_as_a_value_and_a_type_is_a_value() {
        let source = "export const Status = { a: 'a' } as const;\nexport type Status = (typeof Status)[keyof typeof Status];\n";
        assert_eq!(names(&[("a.ts", source)], "a.ts"), [v("Status")]);
    }

    #[test]
    fn export_lists_follow_their_sources_and_type_modifiers() {
        let files = [
            (
                "a.ts",
                "import type { Pet } from './b';\nimport { make } from './b';\ntype Local = number;\nconst local = 1;\nexport { make, Pet, Local, local as renamed };\nexport type { Pet as PetType } from './b';\nexport {\n  helper,\n  type Shape,\n} from './b';\n",
            ),
            (
                "b.ts",
                "export type Pet = { id: number };\nexport function make() {}\nexport const helper = 1;\nexport type Shape = string;\n",
            ),
        ];
        assert_eq!(
            listing(&files, "a.ts"),
            [
                ("make".to_string(), Kind::Value, "b.ts".to_string()),
                ("Pet".to_string(), Kind::Type, "b.ts".to_string()),
                ("Local".to_string(), Kind::Type, "a.ts".to_string()),
                ("renamed".to_string(), Kind::Value, "a.ts".to_string()),
                ("PetType".to_string(), Kind::Type, "b.ts".to_string()),
                ("helper".to_string(), Kind::Value, "b.ts".to_string()),
                ("Shape".to_string(), Kind::Type, "b.ts".to_string()),
            ]
        );
    }

    #[test]
    fn star_exports_resolve_through_generated_files_with_any_import_extension() {
        let files = [
            (
                "index.ts",
                "export * from './a.ts';\nexport * from './sub/index.js';\nexport * as Sub from './sub';\nexport * from './c.mts';\nexport * from './d.mjs';\n",
            ),
            ("c.mts", "export const c = 1;\n"),
            ("d.mts", "export const d = 1;\n"),
            ("a.ts", "export const a = 1;\n"),
            ("sub/index.ts", "export * from './b';\n"),
            ("sub/b.ts", "export type B = 1;\nexport default 1;\n"),
        ];
        assert_eq!(
            names(&files, "index.ts"),
            [v("Sub"), v("a"), t("B"), v("c"), v("d")]
        );
    }

    #[test]
    fn star_exports_resolve_between_folders_outside_the_output() {
        let output = OutputConfig::new("/repo/gen");
        let files = [
            (
                "../api/index.ts",
                "export * from '../gen/runtime';\nexport * from '../shared/b.ts';\n",
            ),
            ("runtime.ts", "export const a = 1;\n"),
            ("/repo/shared/b.ts", "export const b = 1;\n"),
        ];
        let files = files.map(|(path, contents)| (path.to_string(), contents.to_string()));
        let mut resolver = Resolver::new(&output, files.into_iter().collect());
        let Listing::Names(names) = resolver.list("../api/index.ts") else {
            panic!("the files are all written by specmint");
        };
        assert_eq!(names.keys().collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn a_name_two_star_exports_bring_from_different_files_is_ambiguous_and_left_out() {
        let files = [
            ("index.ts", "export * from './a';\nexport * from './b';\n"),
            ("a.ts", "export const x = 1;\nexport const a = 1;\n"),
            ("b.ts", "export const x = 2;\nexport const b = 1;\n"),
        ];
        let output = OutputConfig::new("gen");
        let mut resolver = Resolver::new(
            &output,
            files
                .iter()
                .map(|(path, contents)| (path.to_string(), contents.to_string()))
                .collect(),
        );
        resolver.list("index.ts");
        assert_eq!(names(&files, "index.ts"), [v("a"), v("b")]);
        assert_eq!(
            resolver.take_warnings(),
            [
                "index.ts re-exports `x` from both a.ts and b.ts with `export *`, so it exports neither and barrels leave `x` out"
            ]
        );
    }

    #[test]
    fn a_star_export_of_a_file_specmint_did_not_write_cannot_be_listed() {
        let output = OutputConfig::new("gen");
        let mut resolver = Resolver::new(
            &output,
            [("a.ts".to_string(), "export * from 'zod';\n".to_string())]
                .into_iter()
                .collect(),
        );
        assert_eq!(
            resolver.list("a.ts"),
            Listing::Unlistable("zod".to_string())
        );
    }

    #[test]
    fn a_file_with_only_side_effects_or_comments_exports_nothing() {
        let source = "import './polyfill';\n/**\n * export const no = 1;\n */\nconsole.log('x');\n";
        assert!(names(&[("a.ts", source)], "a.ts").is_empty());
    }
}
