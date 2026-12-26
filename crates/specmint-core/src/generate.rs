use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tracing::info;

use crate::adapter::{
    apply_adapter_options,
    SpecNote, SpecProblem, naming_problems, parse_and_validate, problems_message,
    propagate_discriminators,
};
use crate::config::{Config, DiscriminatorMode, GenerateMode, Validation};
use crate::error::{Error, Result};
use crate::input::Input;
use crate::plugin::{Plugin, PluginContext, PluginRegistry, Selection};
use crate::source::{GenerateFingerprint, SourceLoader, hex_encode};
use crate::write::{outputs_exist, write_outputs};

pub enum ConfigSource {
    Path(PathBuf),
    Json { json: String, path: PathBuf },
}

impl ConfigSource {
    pub fn path(&self) -> &Path {
        match self {
            ConfigSource::Path(path) | ConfigSource::Json { path, .. } => path,
        }
    }

    pub fn load(&self, input: Option<String>) -> Result<Config> {
        let (mut config, config_path) = match self {
            ConfigSource::Path(path) => (Config::load(path)?, path),
            ConfigSource::Json { json, path } => (Config::from_json_str(json)?, path),
        };
        config.resolve_paths(config_path.parent().unwrap_or(Path::new("")));
        if let Some(input) = checked_input(input)? {
            config.input = input;
        }
        Ok(config)
    }
}

pub(crate) fn checked_input(input: Option<String>) -> Result<Option<Input>> {
    if input.as_deref().is_some_and(|i| i.trim().is_empty()) {
        return Err(Error::config("the input argument must not be empty"));
    }
    input.as_deref().map(Input::parse).transpose()
}

pub struct GenerateOptions {
    pub config: ConfigSource,
    pub input: Option<String>,
    pub plugins: Vec<Box<dyn Plugin>>,
    pub mode: Option<GenerateMode>,
    pub plugin_filter: Option<Vec<String>>,
    pub force: bool,
    pub write_schema: Option<PathBuf>,
}

#[derive(Debug, Default)]
pub struct StageTimings {
    pub total: Duration,
    pub fetch: Duration,
    pub parse: Duration,
    pub emit: Duration,
    pub write: Duration,
}

#[derive(Debug)]
pub struct GenerateReport {
    pub written: Vec<PathBuf>,
    pub skipped: bool,
    pub spec_hash: String,
    pub timings: StageTimings,
    pub from_cache: bool,
    pub source_is_remote: bool,
    pub schema_bytes: usize,
    pub problems: Vec<SpecProblem>,
    pub notes: Vec<SpecNote>,
    pub warnings: Vec<String>,
}

pub fn generate(opts: GenerateOptions) -> Result<GenerateReport> {
    let started = Instant::now();
    let config = opts.config.load(opts.input)?;
    let spec_filter = config.spec_filter()?;
    let registry = PluginRegistry::new(opts.plugins)?;
    let selection = registry.select(&config, opts.mode, opts.plugin_filter.as_deref())?;
    if selection.is_empty() {
        return Err(Error::config(
            "no plugins are on (check the config, --mode and --plugins)",
        ));
    }

    let mut timings = StageTimings::default();

    let source_is_remote = config.input.is_remote();
    let t0 = Instant::now();
    let loader = SourceLoader::new(&config.cache)?;
    let schema = loader.load(&config.input, opts.force)?;
    timings.fetch = t0.elapsed();
    info!(
        from_cache = schema.from_cache,
        source_is_remote,
        hash = %schema.content_hash,
        "schema loaded"
    );

    if let Some(path) = &opts.write_schema {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, &schema.bytes)?;
    }

    let t1 = Instant::now();
    let (spec, mut findings) = parse_and_validate(&schema.bytes, config.adapter.validate)?;
    let spec = match config.adapter.discriminator {
        DiscriminatorMode::Preserve => spec,
        DiscriminatorMode::Propagate => propagate_discriminators(spec),
    };
    let spec = spec_filter.apply(spec);
    let (spec, adapted) = apply_adapter_options(spec, &config.adapter)?;
    if config.adapter.validate != Validation::Off {
        if config.adapter.validate == Validation::Strict && !adapted.problems.is_empty() {
            return Err(Error::adapter(problems_message(&adapted.problems)));
        }
        findings.problems.extend(adapted.problems);
        findings.notes.extend(adapted.notes);
    }
    let naming = registry.naming(&config, &spec, &selection)?;
    if config.adapter.validate != Validation::Off {
        let mut collisions = naming_problems(&naming);
        findings.origins.locate_problems(&mut collisions);
        if config.adapter.validate == Validation::Strict && !collisions.is_empty() {
            return Err(Error::adapter(problems_message(&collisions)));
        }
        findings.problems.extend(collisions);
    }
    timings.parse = t1.elapsed();
    let spec_hash = spec.content_hash();
    info!(
        schemas = spec.schemas.len(),
        operations = spec.operations.len(),
        %spec_hash,
        "parsed spec built"
    );

    let ctx = PluginContext {
        config: &config,
        naming: &naming,
        spec: &spec,
    };
    let warnings = selection.warnings(&ctx)?;

    let fingerprint = GenerateFingerprint::in_cache_dir(&config.cache.dir);
    let run_hash = run_hash(&spec_hash, &config, &selection);
    let expected_files = selection.output_files(&config)?;
    if !opts.force
        && fingerprint.read_hash()?.as_deref() == Some(run_hash.as_str())
        && outputs_exist(&config.output.path, &expected_files)
    {
        info!("parsed spec and config unchanged and outputs present; skipping emit");
        return Ok(GenerateReport {
            written: expected_files
                .into_iter()
                .map(|f| config.output.path.join(f))
                .collect(),
            skipped: true,
            spec_hash,
            timings: StageTimings {
                total: started.elapsed(),
                ..timings
            },
            from_cache: schema.from_cache,
            source_is_remote,
            schema_bytes: schema.bytes.len(),
            problems: findings.problems,
            notes: findings.notes,
            warnings,
        });
    }

    let t2 = Instant::now();
    let files = selection.run(&ctx)?;
    timings.emit = t2.elapsed();

    let t3 = Instant::now();
    let clean = config.output.clean && opts.mode != Some(GenerateMode::Types);
    let written = write_outputs(&config.output.path, clean, &files)?;
    timings.write = t3.elapsed();

    fingerprint.write_hash(&run_hash)?;

    Ok(GenerateReport {
        written,
        skipped: false,
        spec_hash,
        timings: StageTimings {
            total: started.elapsed(),
            ..timings
        },
        from_cache: schema.from_cache,
        source_is_remote,
        schema_bytes: schema.bytes.len(),
        problems: findings.problems,
        notes: findings.notes,
        warnings,
    })
}

fn run_hash(spec_hash: &str, config: &Config, selection: &Selection) -> String {
    let mut hasher = Sha256::new();
    hasher.update(env!("CARGO_PKG_VERSION"));
    hasher.update([0]);
    hasher.update(spec_hash);
    hasher.update([0]);
    hasher.update(format!("{config:?}"));
    for name in selection.names() {
        hasher.update([0]);
        hasher.update(name);
    }
    hex_encode(hasher.finalize())
}

pub(crate) fn findings_lines(
    problem_label: &str,
    problems: &[SpecProblem],
    warnings: &[String],
    notes: &[SpecNote],
) -> Vec<String> {
    let problems = problems
        .iter()
        .map(|problem| format!("{problem_label}: {problem}"));
    let warnings = warnings.iter().map(|warning| format!("warning: {warning}"));
    let notes = notes.iter().map(|note| format!("note: {note}"));
    problems.chain(warnings).chain(notes).collect()
}

impl GenerateReport {
    pub fn findings(&self) -> Vec<String> {
        findings_lines("warning", &self.problems, &self.warnings, &self.notes)
    }

    pub fn summary(&self) -> String {
        let cache = if !self.source_is_remote {
            "file"
        } else if self.from_cache {
            "hit"
        } else {
            "miss"
        };
        let ms = |d: Duration| format!("{:.1}ms", d.as_secs_f64() * 1000.0);
        format!(
            "specmint: fetch={} parse={} emit={} write={} total={} schema={} KiB cache={cache}{}",
            ms(self.timings.fetch),
            ms(self.timings.parse),
            ms(self.timings.emit),
            ms(self.timings.write),
            ms(self.timings.total),
            self.schema_bytes.div_ceil(1024),
            if self.skipped {
                " (unchanged, skipped emit)"
            } else {
                ""
            }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogLevel {
    Silent,
    #[default]
    Info,
    Debug,
}

impl LogLevel {
    pub fn parse(value: &str) -> std::result::Result<Self, String> {
        match value {
            "silent" => Ok(Self::Silent),
            "info" => Ok(Self::Info),
            "debug" => Ok(Self::Debug),
            other => Err(format!(
                "unknown log level `{other}` (expected silent, info or debug)"
            )),
        }
    }

    pub fn filter(self) -> &'static str {
        match self {
            Self::Silent => "off",
            Self::Info => "warn",
            Self::Debug => "warn,specmint=debug",
        }
    }

    pub fn prints_more_than_errors(self) -> bool {
        self != Self::Silent
    }
}
