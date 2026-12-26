use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tracing::info;

use crate::adapter::{
    SpecNote, SpecProblem, naming_problems, parse_and_validate, problems_message,
    propagate_discriminators,
};
use crate::config::{Config, DiscriminatorMode, GenerateMode, Validation};
use crate::error::{Error, Result};
use crate::input::Input;
use crate::passes::{OutputPass, OutputPasses, absolute};
use crate::plugin::{OutputFile, Plugin, PluginContext, PluginRegistry, Selection};
use crate::source::{FileHashes, GenerateFingerprint, LoadedSchema, SourceLoader, hex_encode};
use crate::write::{
    FileChange, FileStatus, compare_outputs, manifest_key, outputs_exist, write_outputs,
};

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
    pub dry_run: bool,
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
    pub dry_run: bool,
    pub files: Vec<FileChange>,
    pub passes: Vec<OutputPass>,
    pub root: PathBuf,
    pub error: Option<String>,
}

pub fn generate(opts: GenerateOptions) -> Result<GenerateReport> {
    let started = Instant::now();
    if opts.dry_run && opts.write_schema.is_some() {
        return Err(Error::config(
            "--write-schema writes a file, so it can't be used with --dry-run",
        ));
    }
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
    let loader = SourceLoader::new(&config.cache)?.read_only(opts.dry_run);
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
    let mut warnings = selection.warnings(&ctx)?;

    let fingerprint = GenerateFingerprint::in_cache_dir(&config.cache.dir);
    let recorded = fingerprint.read()?;
    let root = absolute(&config.root.clone().unwrap_or_default());
    let passes = OutputPasses::resolve(&config.output, &root, &mut warnings);
    if opts.dry_run {
        warnings.extend(
            passes
                .missing()
                .map(|missing| format!("{missing}, so a run would fail")),
        );
    }
    let run_hash = run_hash(&spec_hash, &config, &selection, &passes);
    let expected_files = selection.output_files(&config)?;
    let mut report = GenerateReport {
        written: Vec::new(),
        skipped: false,
        spec_hash,
        timings,
        from_cache: schema.from_cache,
        source_is_remote,
        schema_bytes: schema.bytes.len(),
        problems: findings.problems,
        notes: findings.notes,
        warnings,
        dry_run: opts.dry_run,
        files: Vec::new(),
        passes: Vec::new(),
        root,
        error: None,
    };
    if !opts.force
        && recorded.hash.as_deref() == Some(run_hash.as_str())
        && outputs_exist(&config.output.path, &expected_files)
        && outputs_match(&config.output.path, &expected_files, &recorded.files)
    {
        info!("parsed spec and config unchanged and outputs present; skipping emit");
        let paths: Vec<PathBuf> = expected_files
            .into_iter()
            .map(|f| config.output.path.join(f))
            .collect();
        report.skipped = true;
        report.files = paths
            .iter()
            .map(|path| FileChange {
                path: path.clone(),
                status: FileStatus::Unchanged,
            })
            .collect();
        if opts.dry_run {
            report.passes = passes.unrun();
        } else {
            report.written = paths;
        }
        report.timings.total = started.elapsed();
        return Ok(report);
    }

    let t2 = Instant::now();
    let files = selection.run(&ctx)?;
    report.timings.emit = t2.elapsed();

    let clean = config.output.clean && opts.mode != Some(GenerateMode::Types);
    report.files = compare_outputs(&config.output.path, clean, &files, &recorded.files)?;

    if opts.dry_run {
        if !passes.is_empty()
            && recorded.files.is_empty()
            && report
                .files
                .iter()
                .any(|change| change.status == FileStatus::Changed)
        {
            report.warnings.push(format!(
                "there is no record of an earlier run in {}, so the dry run compares the files on disk with what the plugins produce, before any output pass; files that only an output pass changed are listed as changed",
                config.cache.dir.display()
            ));
        }
        report.passes = passes.unrun();
        report.timings.total = started.elapsed();
        return Ok(report);
    }

    fingerprint.remove()?;
    let t3 = Instant::now();
    report.written = write_outputs(&config.output.path, clean, &files)?;
    report.timings.write = t3.elapsed();

    let generated: Vec<PathBuf> = files
        .iter()
        .map(|file| config.output.path.join(&file.relative_path))
        .collect();
    let outcome = passes.run(&generated, &mut report.warnings);
    report.passes = outcome.passes;
    let done_hash = if outcome.ignored_files || outcome.failure.is_some() {
        ""
    } else {
        &run_hash
    };
    let recording =
        written_hashes(&files, &generated).and_then(|hashes| fingerprint.write(done_hash, &hashes));
    report.timings.total = started.elapsed();
    if let Some(message) = outcome.failure {
        if let Err(e) = recording {
            report
                .warnings
                .push(format!("could not record what this run wrote: {e}"));
        }
        report.error = Some(message.clone());
        return Err(Error::Pass {
            message,
            report: Box::new(report),
        });
    }
    recording?;
    Ok(report)
}

fn written_hashes(
    files: &[OutputFile],
    generated: &[PathBuf],
) -> Result<BTreeMap<String, FileHashes>> {
    let mut hashes = BTreeMap::new();
    for (file, path) in files.iter().zip(generated) {
        let on_disk = match std::fs::read(path) {
            Ok(on_disk) => on_disk,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        hashes.insert(
            manifest_key(&file.relative_path),
            FileHashes {
                generated: LoadedSchema::hash_bytes(file.contents.as_bytes()),
                written: LoadedSchema::hash_bytes(&on_disk),
            },
        );
    }
    Ok(hashes)
}

fn outputs_match(
    output_dir: &Path,
    relative_files: &[PathBuf],
    recorded: &BTreeMap<String, FileHashes>,
) -> bool {
    if recorded.is_empty() {
        return true;
    }
    relative_files.iter().all(|relative| {
        let Some(hashes) = recorded.get(&manifest_key(relative)) else {
            return false;
        };
        std::fs::read(output_dir.join(relative))
            .is_ok_and(|bytes| LoadedSchema::hash_bytes(&bytes) == hashes.written)
    })
}

fn run_hash(
    spec_hash: &str,
    config: &Config,
    selection: &Selection,
    passes: &OutputPasses,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(env!("CARGO_PKG_VERSION"));
    hasher.update([0]);
    hasher.update(spec_hash);
    hasher.update([0]);
    hasher.update(format!("{config:?}"));
    hasher.update([0]);
    hasher.update(passes.resolved_tools());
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
