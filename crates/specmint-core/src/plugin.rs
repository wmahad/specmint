use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::adapter::ParsedSpec;
use crate::banner;
use crate::barrel::{self, BarrelFolder, PluginFiles, PluginFolder};
use crate::config::{BannerAndFooter, Config, GenerateMode, OutputConfig};
use crate::error::{Error, Result};
use crate::naming::{Declaration, Naming};
use crate::write::{StarterFile, file_key, from_output};

pub struct OutputFile {
    pub relative_path: PathBuf,
    pub contents: String,
}

pub struct PluginContext<'a> {
    pub config: &'a Config,
    pub naming: &'a Naming,
    pub spec: &'a ParsedSpec,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveDependency {
    pub plugin: &'static str,
    pub other_fix: Option<String>,
}

pub trait Plugin: Send + Sync {
    fn name(&self) -> &'static str;

    fn dependencies(&self) -> &'static [&'static str] {
        &[]
    }

    fn active_dependencies(&self, _config: &Config) -> Result<Vec<ActiveDependency>> {
        Ok(self
            .dependencies()
            .iter()
            .map(|plugin| ActiveDependency {
                plugin,
                other_fix: None,
            })
            .collect())
    }

    fn check_options(&self, _config: &Config) -> Result<()> {
        Ok(())
    }

    fn options_schema(&self, _generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "object" })
    }

    fn writes_test_data(&self) -> bool {
        false
    }

    fn warnings(&self, _ctx: &PluginContext<'_>, _selected: &[&str]) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn declared_names(&self, _ctx: &PluginContext<'_>) -> Result<Vec<Declaration>> {
        Ok(Vec::new())
    }

    fn barrel_folder(&self, _config: &Config) -> Result<Option<BarrelFolder>> {
        Ok(None)
    }

    fn own_folder(&self, _config: &Config) -> Result<Option<String>> {
        Ok(None)
    }

    fn starter_files(&self, _config: &Config) -> Result<Vec<StarterFile>> {
        Ok(Vec::new())
    }

    fn output_files(&self, config: &Config) -> Result<Vec<PathBuf>>;

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>>;
}

#[derive(Default)]
struct OwnFolders(HashMap<String, &'static str>);

impl OwnFolders {
    fn claim(&mut self, output: &OutputConfig, path: &str, plugin: &'static str) -> Result<()> {
        let Some(other) = self.0.insert(file_key(output, path), plugin) else {
            return Ok(());
        };
        let inside = from_output(output, path);
        let moved = if inside == plugin { other } else { plugin };
        let folder = if inside.is_empty() {
            output.path.display().to_string()
        } else {
            inside
        };
        Err(Error::config(format!(
            "plugins.{other} and plugins.{plugin} both write to `{folder}`. Give one its own folder, such as `{moved}: {{ output: {{ path: \"{moved}\" }} }}`."
        )))
    }
}

#[derive(Default)]
pub(crate) struct Writers(HashMap<String, (&'static str, String)>);

impl Writers {
    pub fn claim(&mut self, output: &OutputConfig, path: &str, plugin: &'static str) -> Result<()> {
        let written = from_output(output, path);
        let Some((other, others)) = self.writer_of(output, path) else {
            self.0.insert(Self::key(output, path), (plugin, written));
            return Ok(());
        };
        if other == plugin {
            return Ok(());
        }
        let what = if file_key(output, others) == file_key(output, path) {
            format!("plugins.{other} and plugins.{plugin} both write {written}")
        } else {
            format!(
                "plugins.{other} writes {others} and plugins.{plugin} writes {written}, which are one file where case is ignored, as on macOS and Windows"
            )
        };
        Err(Error::config(format!(
            "{what}; give one of them another output.path"
        )))
    }

    pub fn writer_of(&self, output: &OutputConfig, path: &str) -> Option<(&'static str, &str)> {
        self.0
            .get(&Self::key(output, path))
            .map(|(plugin, written)| (*plugin, written.as_str()))
    }

    fn key(output: &OutputConfig, path: &str) -> String {
        file_key(output, path).to_lowercase()
    }
}

pub fn naming_for<'p>(
    plugins: impl IntoIterator<Item = &'p dyn Plugin>,
    config: &Config,
    spec: &ParsedSpec,
) -> Result<Naming> {
    let plugins: Vec<&dyn Plugin> = plugins.into_iter().collect();
    Naming::new(config.naming.clone())?.with_declarations(spec, |naming| {
        let ctx = PluginContext {
            config,
            naming,
            spec,
        };
        let mut declarations = Vec::new();
        for plugin in &plugins {
            declarations.extend(plugin.declared_names(&ctx)?);
        }
        Ok(declarations)
    })
}

pub fn run_plugin(
    plugin: &dyn Plugin,
    config: &Config,
    spec: &ParsedSpec,
) -> Result<Vec<OutputFile>> {
    run_plugin_with_naming(plugin, config, spec, &naming_for([plugin], config, spec)?)
}

pub(crate) fn run_plugin_with_naming(
    plugin: &dyn Plugin,
    config: &Config,
    spec: &ParsedSpec,
    naming: &Naming,
) -> Result<Vec<OutputFile>> {
    plugin.generate(&PluginContext {
        config,
        naming,
        spec,
    })
}

pub fn run_plugin_as_written(
    plugin: &dyn Plugin,
    config: &Config,
    spec: &ParsedSpec,
) -> Result<Vec<OutputFile>> {
    run_plugin_as_written_with_naming(plugin, config, spec, &naming_for([plugin], config, spec)?)
}

pub(crate) fn run_plugin_as_written_with_naming(
    plugin: &dyn Plugin,
    config: &Config,
    spec: &ParsedSpec,
    naming: &Naming,
) -> Result<Vec<OutputFile>> {
    generate_as_written(
        plugin,
        &PluginContext {
            config,
            naming,
            spec,
        },
    )
}

fn generate_as_written(plugin: &dyn Plugin, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
    let banner_and_footer = banner::for_plugin(ctx.config, &ctx.spec.meta, plugin.name())?;
    Ok(plugin
        .generate(ctx)?
        .into_iter()
        .map(|file| wrapped(&banner_and_footer, file))
        .collect())
}

fn wrapped(banner_and_footer: &BannerAndFooter, file: OutputFile) -> OutputFile {
    OutputFile {
        contents: banner_and_footer.wrap(&file.contents),
        ..file
    }
}

pub struct Emitted {
    pub files: Vec<OutputFile>,
    pub warnings: Vec<String>,
}

pub(crate) fn emit(
    plugins: &[&dyn Plugin],
    ctx: &PluginContext<'_>,
    as_written: bool,
) -> Result<Emitted> {
    let mut generated = Vec::with_capacity(plugins.len());
    for plugin in plugins {
        tracing::info!(plugin = plugin.name(), "running plugin");
        generated.push((*plugin, plugin.generate(ctx)?));
    }
    let mut listed = Vec::with_capacity(generated.len());
    for (plugin, files) in &generated {
        listed.push(PluginFiles {
            plugin: plugin.name(),
            folder: plugin.barrel_folder(ctx.config)?,
            files,
        });
    }
    let barrels = barrel::build(ctx.config, &listed)?;
    let finish = |plugin: Option<&str>, file: OutputFile| -> Result<OutputFile> {
        if !as_written {
            return Ok(file);
        }
        let banner_and_footer = match plugin {
            Some(plugin) => banner::for_plugin(ctx.config, &ctx.spec.meta, plugin)?,
            None => banner::for_output(ctx.config, &ctx.spec.meta),
        };
        Ok(wrapped(&banner_and_footer, file))
    };
    let mut files = Vec::new();
    for (plugin, plugin_files) in generated {
        for file in plugin_files {
            files.push(finish(Some(plugin.name()), file)?);
        }
    }
    for barrel_file in barrels.files {
        files.push(finish(barrel_file.plugin, barrel_file.file)?);
    }
    Ok(Emitted {
        files,
        warnings: barrels.warnings,
    })
}

pub struct PluginRegistry {
    plugins: Vec<Box<dyn Plugin>>,
}

impl PluginRegistry {
    pub fn new(plugins: Vec<Box<dyn Plugin>>) -> Result<Self> {
        Ok(Self {
            plugins: dependency_order(plugins)?,
        })
    }

    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.plugins.iter().map(|p| p.name())
    }

    pub(crate) fn config_with_every_plugin(&self) -> Result<Config> {
        let mut plugins: serde_json::Map<String, serde_json::Value> = self
            .names()
            .map(|name| (name.to_string(), serde_json::Value::Bool(true)))
            .collect();
        let defaults = Config::for_plugins(serde_json::json!({ "plugins": plugins }))?;
        let mut folders = HashSet::new();
        for plugin in &self.plugins {
            let Some(folder) = plugin.own_folder(&defaults)? else {
                continue;
            };
            if !folders.insert(folder) {
                plugins[plugin.name()] = serde_json::json!({ "output": { "path": plugin.name() } });
            }
        }
        Config::for_plugins(serde_json::json!({ "plugins": plugins }))
    }

    pub fn naming(
        &self,
        config: &Config,
        spec: &ParsedSpec,
        selection: &Selection<'_>,
    ) -> Result<Naming> {
        naming_for(
            self.plugins
                .iter()
                .map(|plugin| plugin.as_ref())
                .filter(|plugin| {
                    config.plugins.is_on(plugin.name())
                        || selection.names().any(|name| name == plugin.name())
                }),
            config,
            spec,
        )
    }

    pub fn select(
        &self,
        config: &Config,
        mode: Option<GenerateMode>,
        filter: Option<&[String]>,
    ) -> Result<Selection<'_>> {
        for name in config.plugins.names() {
            self.check_known(name)?;
        }
        let filter: Option<HashSet<&str>> = match filter {
            Some(names) => {
                for name in names {
                    self.check_known(name)?;
                }
                Some(names.iter().map(String::as_str).collect())
            }
            None => None,
        };

        let mut selected = Vec::new();
        let mut off = HashMap::new();
        for plugin in &self.plugins {
            plugin.check_options(config)?;
            let on_in_config = config.plugins.is_on(plugin.name());
            let reason = match &filter {
                Some(names) if !names.contains(plugin.name()) => Some(OffBecause::NotInFilter),
                Some(_) => None,
                None if !on_in_config => Some(OffBecause::Config),
                None if mode == Some(GenerateMode::Types) && plugin.writes_test_data() => {
                    Some(OffBecause::TypesMode)
                }
                None => None,
            };
            match reason {
                Some(reason) => {
                    off.insert(plugin.name(), reason);
                }
                None => selected.push(plugin.as_ref()),
            }
        }
        check_active_dependencies(&selected, &off, config)?;
        self.check_output_files(config, &selected)?;
        Ok(Selection { plugins: selected })
    }

    fn check_output_files(&self, config: &Config, selected: &[&dyn Plugin]) -> Result<()> {
        let mut writers = Writers::default();
        let mut folders = OwnFolders::default();
        for plugin in &self.plugins {
            let is_selected = selected.iter().any(|other| other.name() == plugin.name());
            if !is_selected && !config.plugins.is_on(plugin.name()) {
                continue;
            }
            if let Some(folder) = plugin.own_folder(config)? {
                folders.claim(&config.output, &folder, plugin.name())?;
            }
            for file in plugin.output_files(config)? {
                writers.claim(&config.output, &file.to_string_lossy(), plugin.name())?;
            }
        }
        Ok(())
    }

    pub fn starter_files(
        &self,
        config: &Config,
        selection: &Selection<'_>,
    ) -> Result<Vec<StarterFile>> {
        let mut files = Vec::new();
        for plugin in &self.plugins {
            let selected = selection.names().any(|name| name == plugin.name());
            if !selected && !config.plugins.is_on(plugin.name()) {
                continue;
            }
            files.extend(
                plugin
                    .starter_files(config)?
                    .into_iter()
                    .map(|file| StarterFile {
                        needed: file.needed && selected,
                        ..file
                    }),
            );
        }
        Ok(files)
    }

    fn check_known(&self, name: &str) -> Result<()> {
        if self.plugins.iter().any(|p| p.name() == name) {
            return Ok(());
        }
        let known: Vec<_> = self.names().collect();
        Err(Error::config(format!(
            "unknown plugin `{name}` (known plugins: {})",
            known.join(", ")
        )))
    }
}

#[derive(Debug, Clone, Copy)]
enum OffBecause {
    Config,
    NotInFilter,
    TypesMode,
}

impl OffBecause {
    fn why_and_fix(self, plugin: &str) -> (&'static str, String) {
        match self {
            Self::Config => ("which is off", format!("Switch on `{plugin}`")),
            Self::NotInFilter => (
                "which is not in --plugins",
                format!("Add `{plugin}` to --plugins"),
            ),
            Self::TypesMode => (
                "which --mode types skips",
                "Run without --mode types".to_string(),
            ),
        }
    }
}

fn check_active_dependencies(
    selected: &[&dyn Plugin],
    off: &HashMap<&'static str, OffBecause>,
    config: &Config,
) -> Result<()> {
    for plugin in selected {
        for dependency in plugin.active_dependencies(config)? {
            if !plugin.dependencies().contains(&dependency.plugin) {
                return Err(Error::plugin(
                    plugin.name(),
                    format!(
                        "depends on `{0}` with this config, but `{0}` is not in its dependencies()",
                        dependency.plugin
                    ),
                ));
            }
            let Some(reason) = off.get(dependency.plugin) else {
                continue;
            };
            let (why, fix) = reason.why_and_fix(dependency.plugin);
            let fix = match &dependency.other_fix {
                Some(other_fix) => format!("{fix}, or {other_fix}."),
                None => format!("{fix}."),
            };
            return Err(Error::plugin(
                plugin.name(),
                format!("needs the `{}` plugin, {why}. {fix}", dependency.plugin),
            ));
        }
    }
    Ok(())
}

pub struct Selection<'a> {
    plugins: Vec<&'a dyn Plugin>,
}

impl Selection<'_> {
    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.plugins.iter().map(|p| p.name())
    }

    pub fn output_files(&self, config: &Config) -> Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        for plugin in &self.plugins {
            files.extend(plugin.output_files(config)?);
        }
        files.extend(barrel::top_paths(config, &self.barrel_folders(config)?)?);
        Ok(files)
    }

    pub fn asks_for_barrels(&self, config: &Config) -> Result<bool> {
        barrel::is_asked_for(config, &self.barrel_folders(config)?)
    }

    fn barrel_folders(&self, config: &Config) -> Result<Vec<PluginFolder>> {
        self.plugins
            .iter()
            .map(|plugin| {
                Ok(PluginFolder {
                    plugin: plugin.name(),
                    folder: plugin.barrel_folder(config)?,
                })
            })
            .collect()
    }

    pub fn warnings(&self, ctx: &PluginContext<'_>) -> Result<Vec<String>> {
        let selected: Vec<&str> = self.names().collect();
        let mut warnings = Vec::new();
        for plugin in &self.plugins {
            warnings.extend(plugin.warnings(ctx, &selected)?);
        }
        Ok(warnings)
    }

    pub fn run(&self, ctx: &PluginContext<'_>) -> Result<Emitted> {
        emit(&self.plugins, ctx, true)
    }
}

fn dependency_order(plugins: Vec<Box<dyn Plugin>>) -> Result<Vec<Box<dyn Plugin>>> {
    let mut index: HashMap<&'static str, usize> = HashMap::new();
    for (i, plugin) in plugins.iter().enumerate() {
        if index.insert(plugin.name(), i).is_some() {
            return Err(Error::plugin(
                plugin.name(),
                "plugin registered twice".to_string(),
            ));
        }
    }

    for plugin in &plugins {
        for dep in plugin.dependencies() {
            if !index.contains_key(dep) {
                return Err(Error::plugin(
                    plugin.name(),
                    format!("unknown dependency `{dep}`"),
                ));
            }
        }
    }

    let mut placed = vec![false; plugins.len()];
    let mut order = Vec::with_capacity(plugins.len());
    while order.len() < plugins.len() {
        let next = plugins.iter().enumerate().position(|(i, plugin)| {
            !placed[i] && plugin.dependencies().iter().all(|dep| placed[index[dep]])
        });
        let Some(i) = next else {
            let stuck: Vec<&'static str> = plugins
                .iter()
                .zip(&placed)
                .filter(|(_, placed)| !**placed)
                .map(|(p, _)| p.name())
                .collect();
            return Err(Error::plugin(
                stuck[0],
                format!("cyclic plugin dependencies: {}", stuck.join(", ")),
            ));
        };
        placed[i] = true;
        order.push(i);
    }

    let mut slots: Vec<Option<Box<dyn Plugin>>> = plugins.into_iter().map(Some).collect();
    Ok(order
        .into_iter()
        .map(|i| slots[i].take().expect("each index appears once"))
        .collect())
}
