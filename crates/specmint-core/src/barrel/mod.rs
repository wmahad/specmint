mod exports;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use indexmap::{IndexMap, IndexSet};

use crate::config::{BarrelType, Config, PluginBarrel, PluginBarrelOptions};
use crate::error::{Error, Result};
use crate::naming::{quote, to_case};
use crate::plugin::{OutputFile, Writers};
use crate::write::{from_output, import_between};

use exports::{Kind, Listing, Resolver};

pub const BARREL_FILE: &str = "index.ts";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarrelFolder {
    pub path: String,
    pub internal: Vec<String>,
    pub public: Vec<String>,
    pub single_file: bool,
}

impl BarrelFolder {
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            internal: Vec::new(),
            public: Vec::new(),
            single_file: false,
        }
    }

    fn placed(&self, config: &Config) -> Self {
        let place = |path: &String| from_output(&config.output, path);
        Self {
            path: place(&self.path),
            internal: self.internal.iter().map(place).collect(),
            public: self.public.iter().map(place).collect(),
        }
    }
}

fn written_folder(folder: &Option<BarrelFolder>) -> Option<&BarrelFolder> {
    folder.as_ref().filter(|folder| !folder.single_file)
}

pub struct PluginFolder {
    pub plugin: &'static str,
    pub folder: Option<BarrelFolder>,
}

pub struct PluginFiles<'a> {
    pub plugin: &'static str,
    pub folder: Option<BarrelFolder>,
    pub files: &'a [OutputFile],
}

pub struct BarrelFile {
    pub plugin: Option<&'static str>,
    pub file: OutputFile,
}

#[derive(Default)]
pub struct Barrels {
    pub files: Vec<BarrelFile>,
    pub warnings: Vec<String>,
}

pub fn setting(
    config: &Config,
    plugin: &str,
    has_folder: bool,
) -> Result<Option<PluginBarrelOptions>> {
    let own = config
        .plugins
        .output(plugin)?
        .and_then(|output| output.barrel);
    Ok(match own {
        Some(PluginBarrel::Off) => None,
        Some(PluginBarrel::On(options)) => Some(options),
        None => match config.output.barrel.0 {
            Some(barrel_type) => Some(PluginBarrelOptions::flat(barrel_type)),
            None => has_folder.then(|| PluginBarrelOptions::flat(BarrelType::Named)),
        },
    })
}

pub fn top_paths(config: &Config, plugins: &[PluginFolder]) -> Result<Vec<PathBuf>> {
    let root = config.output.barrel.0.is_some();
    let mut paths = Vec::new();
    for PluginFolder { plugin, folder } in plugins {
        let Some(folder) = written_folder(folder) else {
            continue;
        };
        let folder = folder.placed(config);
        if setting(config, plugin, true)?.is_none() || (root && folder.path.is_empty()) {
            continue;
        }
        paths.push(PathBuf::from(join(&folder.path, BARREL_FILE)));
    }
    if root {
        paths.push(PathBuf::from(BARREL_FILE));
    }
    Ok(paths)
}

pub fn is_asked_for(config: &Config, plugins: &[PluginFolder]) -> Result<bool> {
    for PluginFolder { plugin, folder } in plugins {
        if setting(config, plugin, written_folder(folder).is_some())?.is_some() {
            return Ok(true);
        }
    }
    Ok(config.output.barrel.0.is_some())
}

pub fn build(config: &Config, plugins: &[PluginFiles<'_>]) -> Result<Barrels> {
    let mut written = Writers::default();
    for plugin in plugins {
        for file in plugin.files {
            written.claim(
                &config.output,
                &file.relative_path.to_string_lossy(),
                plugin.plugin,
            )?;
        }
    }
    let mut builder = Builder {
        config,
        resolver: Resolver::new(
            &config.output,
            plugins
                .iter()
                .flat_map(|plugin| plugin.files)
                .map(|file| (placed(config, &file.relative_path), file.contents.clone()))
                .collect(),
        ),
        warnings: IndexSet::new(),
        files: Vec::new(),
        written,
        runtime_values: BTreeMap::new(),
    };
    let root = config.output.barrel.0;
    let mut root_entries = Entries::default();
    for plugin in plugins {
        for file in plugin.folder.iter().flat_map(|folder| &folder.public) {
            builder.add_runtime_values(&from_output(&config.output, file));
        }
    }
    for plugin in plugins {
        let folder = written_folder(&plugin.folder);
        let Some(options) = setting(config, plugin.plugin, folder.is_some())? else {
            continue;
        };
        match folder {
            None => {
                if options.is_nested() {
                    builder.warnings.insert(format!(
                        "plugins.{0}.output.barrel sets nested or namespace, but {0} writes a single file, so it has no folder barrels",
                        plugin.plugin
                    ));
                }
                if root.is_none() {
                    builder.warnings.insert(format!(
                        "plugins.{0}.output.barrel writes nothing, because {0} writes a single file, which only a root barrel re-exports; set output.barrel",
                        plugin.plugin
                    ));
                } else {
                    let internal = plugin.folder.iter().flat_map(|folder| &folder.internal);
                    let internal: Vec<String> = internal.map(|dir| normalize(dir)).collect();
                    let public = plugin.folder.iter().flat_map(|folder| &folder.public);
                    let mut files: Vec<String> = plugin
                        .files
                        .iter()
                        .map(|file| placed(config, &file.relative_path))
                        .filter(|path| is_module(path))
                        .filter(|path| !internal.iter().any(|dir| inside(path, dir)))
                        .collect();
                    files.sort();
                    files.extend(public.map(|file| normalize(file)));
                    root_entries.sources.extend(
                        files
                            .into_iter()
                            .map(|path| Source::new(path, options.barrel_type)),
                    );
                }
            }
            Some(folder) => {
                let folder = &folder.placed(config);
                let absorbed = root.is_some() && folder.path.is_empty();
                let top = builder.folder_barrels(plugin, folder, options, absorbed)?;
                match top {
                    Some(entries) => {
                        root_entries.sources.extend(entries.sources);
                        root_entries.namespaces.extend(entries.namespaces);
                    }
                    None => {
                        let Some(barrel_type) = root else {
                            continue;
                        };
                        root_entries
                            .sources
                            .push(Source::new(join(&folder.path, BARREL_FILE), barrel_type));
                    }
                }
            }
        }
    }
    if root.is_some() {
        builder.write(None, BARREL_FILE.to_string(), root_entries)?;
    }
    Ok(Barrels {
        files: builder.files,
        warnings: builder.warnings.into_iter().collect(),
    })
}

struct Source {
    path: String,
    barrel_type: BarrelType,
}

impl Source {
    fn new(path: String, barrel_type: BarrelType) -> Self {
        Self { path, barrel_type }
    }
}

#[derive(Default)]
struct Entries {
    sources: Vec<Source>,
    namespaces: Vec<Namespace>,
}

struct Namespace {
    name: String,
    barrel: String,
}

struct Taken {
    origin: String,
    source: String,
    kind: Kind,
    starred: bool,
}

struct Builder<'a> {
    config: &'a Config,
    resolver: Resolver<'a>,
    warnings: IndexSet<String>,
    files: Vec<BarrelFile>,
    written: Writers,
    runtime_values: BTreeMap<String, String>,
}

impl Builder<'_> {
    fn add_runtime_values(&mut self, file: &str) {
        if let Listing::Names(names) = self.resolver.list(file) {
            self.runtime_values.extend(
                names
                    .into_iter()
                    .filter(|(name, export)| name != "default" && export.kind == Kind::Value)
                    .map(|(name, export)| (name, export.origin)),
            );
        }
        self.warnings.extend(self.resolver.take_warnings());
    }

    fn runtime_values_in(&mut self, sources: &[Source]) -> BTreeMap<String, Taken> {
        let mut values = BTreeMap::new();
        for source in sources {
            let Listing::Names(names) = self.resolver.list(&source.path) else {
                continue;
            };
            for (name, export) in names {
                if self.runtime_values.get(&name) == Some(&export.origin) {
                    values.entry(name).or_insert(Taken {
                        origin: export.origin,
                        source: source.path.clone(),
                        kind: export.kind,
                        starred: source.barrel_type == BarrelType::All,
                    });
                }
            }
        }
        values
    }

    fn folder_barrels(
        &mut self,
        plugin: &PluginFiles<'_>,
        folder: &BarrelFolder,
        options: PluginBarrelOptions,
        absorbed: bool,
    ) -> Result<Option<Entries>> {
        let config = self.config;
        let leaves: Vec<String> = plugin
            .files
            .iter()
            .map(|file| placed(config, &file.relative_path))
            .filter(|path| is_module(path) && inside(path, &folder.path))
            .filter(|path| !folder.internal.iter().any(|dir| inside(path, dir)))
            .filter(|path| file_name(path) != BARREL_FILE)
            .collect();
        let mut dirs: BTreeSet<String> = BTreeSet::new();
        dirs.insert(folder.path.clone());
        for leaf in &leaves {
            let mut dir = parent(leaf);
            while dir != folder.path && inside(&dir, &folder.path) {
                dirs.insert(dir.clone());
                dir = parent(&dir);
            }
        }
        if options.is_nested() && dirs.len() == 1 {
            self.warnings.insert(format!(
                "plugins.{0}.output.barrel sets nested or namespace, but {0} writes no subfolders, so its barrel is flat",
                plugin.plugin
            ));
        }
        let mut ordered: Vec<&String> = dirs.iter().collect();
        ordered.sort_by_key(|dir| std::cmp::Reverse(depth(dir)));
        let mut top = None;
        for dir in ordered {
            let children: Vec<&String> = dirs
                .iter()
                .filter(|other| *other != dir && parent(other) == *dir)
                .collect();
            let mut sources: Vec<String> = if options.is_nested() {
                leaves
                    .iter()
                    .filter(|leaf| parent(leaf) == *dir)
                    .cloned()
                    .chain(children.iter().map(|child| join(child, BARREL_FILE)))
                    .collect()
            } else {
                leaves
                    .iter()
                    .filter(|leaf| inside(leaf, dir))
                    .cloned()
                    .collect()
            };
            sources.sort();
            let namespaces = if options.namespace {
                children
                    .iter()
                    .map(|child| Namespace {
                        name: namespace_name(file_name(child)),
                        barrel: join(child, BARREL_FILE),
                    })
                    .collect()
            } else {
                Vec::new()
            };
            if *dir == folder.path {
                sources.extend(folder.public.iter().cloned());
            }
            let entries = Entries {
                sources: sources
                    .into_iter()
                    .map(|path| Source::new(path, options.barrel_type))
                    .collect(),
                namespaces,
            };
            if *dir == folder.path && absorbed {
                top = Some(entries);
                continue;
            }
            self.write(Some(plugin.plugin), join(dir, BARREL_FILE), entries)?;
        }
        Ok(top)
    }

    fn write(
        &mut self,
        plugin: Option<&'static str>,
        path: String,
        entries: Entries,
    ) -> Result<()> {
        if let Some((other, others)) = self.written.writer_of(&self.config.output, &path) {
            let writer = match plugin {
                Some(plugin) => format!("the {plugin} barrel"),
                None => "the root barrel".to_string(),
            };
            let spelled = if others == path {
                String::new()
            } else {
                format!(" as {path}, one file where case is ignored, as on macOS and Windows")
            };
            return Err(Error::config(format!(
                "{other} writes {others}, which {writer} also writes{spelled}; give {other} another output.path or set its output.barrel to false"
            )));
        }
        let contents = self.render(&path, entries);
        self.written.claim(
            &self.config.output,
            &path,
            plugin.unwrap_or("the root barrel"),
        )?;
        self.resolver.add(path.clone(), contents.clone());
        self.files.push(BarrelFile {
            plugin,
            file: OutputFile {
                relative_path: PathBuf::from(path),
                contents,
            },
        });
        Ok(())
    }

    fn render(&mut self, barrel: &str, entries: Entries) -> String {
        let mut taken: IndexMap<String, Taken> = IndexMap::new();
        let mut lines = Vec::new();
        let mut overrides: IndexSet<String> = IndexSet::new();
        let runtime_values = self.runtime_values_in(&entries.sources);
        for Source {
            path: source,
            barrel_type,
        } in entries.sources
        {
            let specifier = quote(&import_between(&self.config.output, barrel, &source));
            if self.resolver.has_default(&source) {
                self.warnings.insert(format!(
                    "{source} has a default export, which barrels do not re-export"
                ));
            }
            let listing = self.resolver.list(&source);
            self.warnings.extend(self.resolver.take_warnings());
            let mut names = match listing {
                Listing::Unlistable(from) => {
                    self.warnings.insert(format!(
                        "{source} re-exports everything from {from}, which specmint did not write, so {barrel} re-exports {source} with export * and cannot check it for duplicate names"
                    ));
                    lines.push(format!("export * from {specifier};"));
                    continue;
                }
                Listing::Names(names) => names,
            };
            names.shift_remove("default");
            if names.is_empty() {
                self.warnings.insert(format!(
                    "{source} exports nothing, so {barrel} leaves it out"
                ));
                continue;
            }
            let starred = barrel_type == BarrelType::All;
            let mut values = Vec::new();
            let mut types = Vec::new();
            for (name, export) in names {
                if let Some(runtime) = runtime_values.get(&name)
                    && export.kind == Kind::Value
                    && runtime.origin != export.origin
                {
                    self.warnings.insert(format!(
                        "`{name}` is exported by both {0} and {1}, so barrels re-export the runtime's from {1}; import the other one from {0}",
                        export.origin, runtime.origin
                    ));
                    if starred && runtime.starred {
                        overrides.insert(name);
                    }
                    continue;
                }
                match taken.get(&name) {
                    Some(first) if first.origin == export.origin => {}
                    Some(first) => {
                        self.warnings.insert(format!(
                            "`{name}` is exported by both {0} and {1}, so barrels re-export the one from {0}",
                            first.origin, export.origin
                        ));
                        if starred && first.starred {
                            overrides.insert(name);
                        }
                    }
                    None => {
                        match export.kind {
                            Kind::Value => values.push(name.clone()),
                            Kind::Type => types.push(name.clone()),
                        }
                        taken.insert(
                            name,
                            Taken {
                                origin: export.origin,
                                source: source.clone(),
                                kind: export.kind,
                                starred,
                            },
                        );
                    }
                }
            }
            if starred {
                lines.push(format!("export * from {specifier};"));
                continue;
            }
            if !values.is_empty() {
                lines.push(format!(
                    "export {{ {} }} from {specifier};",
                    values.join(", ")
                ));
            }
            if !types.is_empty() {
                lines.push(format!(
                    "export type {{ {} }} from {specifier};",
                    types.join(", ")
                ));
            }
        }
        for Namespace {
            name,
            barrel: sub_barrel,
        } in entries.namespaces
        {
            if let Some(Taken { origin, .. }) = taken.get(&name) {
                self.warnings.insert(format!(
                    "the namespace `{name}` for {sub_barrel} has the name of an export of {origin}, so {barrel} keeps the export and leaves the namespace out"
                ));
                continue;
            }
            let specifier = quote(&import_between(&self.config.output, barrel, &sub_barrel));
            lines.push(format!("export * as {name} from {specifier};"));
            taken.insert(
                name,
                Taken {
                    origin: sub_barrel.clone(),
                    source: sub_barrel,
                    kind: Kind::Value,
                    starred: false,
                },
            );
        }
        for name in overrides {
            let first = &taken[&name];
            let specifier = quote(&import_between(&self.config.output, barrel, &first.source));
            let keyword = match first.kind {
                Kind::Value => "export",
                Kind::Type => "export type",
            };
            lines.push(format!("{keyword} {{ {name} }} from {specifier};"));
        }
        if lines.is_empty() {
            return "export {};\n".to_string();
        }
        let mut contents = lines.join("\n");
        contents.push('\n');
        contents
    }
}

pub fn namespace_name(folder: &str) -> String {
    let name: String = to_case(folder, crate::config::CaseStyle::PascalCase)
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
        .collect();
    if name.starts_with(char::is_alphabetic) {
        name
    } else {
        format!("_{name}")
    }
}

fn is_module(path: &str) -> bool {
    [(".ts", ".d.ts"), (".mts", ".d.mts")]
        .iter()
        .any(|(module, declaration)| path.ends_with(module) && !path.ends_with(declaration))
}

fn placed(config: &Config, path: &std::path::Path) -> String {
    from_output(&config.output, &path.to_string_lossy())
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

fn parent(path: &str) -> String {
    path.rsplit_once('/')
        .map(|(dir, _)| dir.to_string())
        .unwrap_or_default()
}

fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

fn inside(path: &str, dir: &str) -> bool {
    dir.is_empty()
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn depth(path: &str) -> usize {
    if path.is_empty() {
        0
    } else {
        path.matches('/').count() + 1
    }
}
