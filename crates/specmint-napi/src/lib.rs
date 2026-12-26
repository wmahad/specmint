use std::path::{Path, PathBuf};
use std::sync::Once;

use napi::bindgen_prelude::Unknown;
use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi_derive::napi;
use tracing_subscriber::EnvFilter;

use specmint::adapter::{SpecNote, SpecProblem};
use specmint::config::GenerateMode;
use specmint::generate::{ConfigSource, GenerateOptions, GenerateReport, LogLevel};
use specmint::report::{ConfigReport, Reporter, run_json};
use specmint::validate::{ValidateOptions, ValidateReport};
use specmint::watch::{DEBOUNCE, WatchEvent, affected_configs, changed_line, watch_targets};

#[napi(object)]
pub struct GenerateOptionsJs {
    pub config_path: String,
    pub config_json: Option<String>,
    pub input: Option<String>,
    pub mode: Option<String>,
    pub plugins: Option<Vec<String>>,
    pub force: Option<bool>,
    pub log_level: Option<String>,
    pub dry_run: Option<bool>,
    pub report_failures: Option<bool>,
}

#[napi(object)]
pub struct GenerateReportJs {
    pub written: Vec<String>,
    pub skipped: bool,
    pub spec_hash: String,
    pub from_cache: bool,
    pub summary: String,
    pub problems: Vec<SpecProblemJs>,
    pub notes: Vec<SpecNoteJs>,
    pub warnings: Vec<String>,
    pub findings: Vec<String>,
    pub dry_run: bool,
    pub changes: Vec<String>,
    pub passes: Vec<String>,
    pub dry_run_summary: String,
    pub json: String,
    pub error: Option<String>,
}

#[napi(object)]
pub struct SpecProblemJs {
    pub message: String,
    pub location: String,
    pub text: String,
}

#[napi(object)]
pub struct SpecNoteJs {
    pub message: String,
    pub location: String,
    pub text: String,
}

#[napi(object)]
pub struct ValidateOptionsJs {
    pub config_path: Option<String>,
    pub config_json: Option<String>,
    pub input: Option<String>,
    pub cache_dir_without_config: String,
    pub log_level: Option<String>,
}

#[napi(object)]
pub struct ValidateReportJs {
    pub input: String,
    pub valid: bool,
    pub problems: Vec<SpecProblemJs>,
    pub notes: Vec<SpecNoteJs>,
    pub warnings: Vec<String>,
    pub findings: Vec<String>,
}

fn spec_problem_js(problem: &SpecProblem) -> SpecProblemJs {
    SpecProblemJs {
        text: problem.to_string(),
        message: problem.message.clone(),
        location: problem.location.clone(),
    }
}

fn spec_note_js(note: &SpecNote) -> SpecNoteJs {
    SpecNoteJs {
        text: note.to_string(),
        message: note.message.clone(),
        location: note.location.clone(),
    }
}

fn to_napi_err(err: specmint::Error) -> napi::Error {
    napi::Error::from_reason(err.to_string())
}

fn report_js(report: GenerateReport) -> GenerateReportJs {
    GenerateReportJs {
        summary: report.summary(),
        findings: report.findings(),
        dry_run: report.dry_run,
        changes: report.change_lines(),
        passes: report.pass_lines(),
        dry_run_summary: report.dry_run_summary(),
        json: report.config_report().json(),
        error: report.error.clone(),
        written: report
            .written
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        skipped: report.skipped,
        spec_hash: report.spec_hash,
        from_cache: report.from_cache,
        problems: report.problems.iter().map(spec_problem_js).collect(),
        notes: report.notes.iter().map(spec_note_js).collect(),
        warnings: report.warnings,
    }
}

fn validate_report_js(report: ValidateReport) -> ValidateReportJs {
    ValidateReportJs {
        valid: report.is_valid(),
        problems: report.problems.iter().map(spec_problem_js).collect(),
        notes: report.notes.iter().map(spec_note_js).collect(),
        findings: report.findings(),
        warnings: report.warnings,
        input: report.input,
    }
}

fn config_source(path: String, json: Option<String>) -> ConfigSource {
    match json {
        Some(json) => ConfigSource::Json {
            json,
            path: path.into(),
        },
        None => ConfigSource::Path(path.into()),
    }
}

fn init_logging(level: LogLevel) {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let filter =
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(level.filter()));
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr)
            .try_init();
    });
}

fn parse_mode(mode: Option<&str>) -> napi::Result<Option<GenerateMode>> {
    mode.map(GenerateMode::parse)
        .transpose()
        .map_err(napi::Error::from_reason)
}

fn start_logging(level: Option<&str>) -> napi::Result<()> {
    let level = match level {
        Some(level) => LogLevel::parse(level).map_err(napi::Error::from_reason)?,
        None => LogLevel::default(),
    };
    init_logging(level);
    Ok(())
}

#[napi]
pub fn generate(options: GenerateOptionsJs) -> napi::Result<GenerateReportJs> {
    start_logging(options.log_level.as_deref())?;
    let report_failures = options.report_failures.unwrap_or(false);
    let result = specmint::generate(GenerateOptions {
        config: config_source(options.config_path, options.config_json),
        input: options.input,
        mode: parse_mode(options.mode.as_deref())?,
        plugins: specmint_plugins::builtin(),
        plugin_filter: options.plugins,
        force: options.force.unwrap_or(false),
        write_schema: None,
        dry_run: options.dry_run.unwrap_or(false),
    });
    match result {
        Ok(report) => Ok(report_js(report)),
        Err(specmint::Error::Pass { report, .. }) if report_failures => Ok(report_js(*report)),
        Err(err) => Err(to_napi_err(err)),
    }
}

#[napi(js_name = "isJsonReporter")]
pub fn is_json_reporter(name: String) -> napi::Result<bool> {
    Reporter::parse(&name)
        .map(|reporter| reporter == Reporter::Json)
        .map_err(napi::Error::from_reason)
}

#[napi(js_name = "runReport")]
pub fn run_report(dry_run: bool, errors: Vec<String>, configs: Vec<String>) -> String {
    run_json(dry_run, &errors, &configs)
}

#[napi(js_name = "failedConfigReport")]
pub fn failed_config_report(name: Option<String>, message: String) -> String {
    ConfigReport::failed(name.as_deref(), &message).json()
}

#[napi]
pub fn validate(options: ValidateOptionsJs) -> napi::Result<ValidateReportJs> {
    start_logging(options.log_level.as_deref())?;
    specmint::validate::validate(ValidateOptions {
        config: options
            .config_path
            .map(|path| config_source(path, options.config_json)),
        input: options.input,
        cache_dir_without_config: options.cache_dir_without_config.into(),
        plugins: specmint_plugins::builtin(),
    })
    .map(validate_report_js)
    .map_err(to_napi_err)
}

#[napi(object)]
pub struct ConfigOptionsJs {
    pub config_path: String,
    pub config_json: Option<String>,
    pub input: Option<String>,
}

#[napi(object)]
pub struct WatchTargetsJs {
    pub files: Vec<String>,
    pub specs_by_config: Vec<Vec<String>>,
    pub announcement: String,
}

#[napi(js_name = "watchTargets")]
pub fn watch_targets_js(options: ConfigOptionsJs) -> WatchTargetsJs {
    let targets = watch_targets(
        &config_source(options.config_path, options.config_json),
        options.input,
    );
    WatchTargetsJs {
        files: displayed(&targets.files),
        specs_by_config: targets
            .specs_by_config
            .iter()
            .map(|specs| displayed(specs))
            .collect(),
        announcement: targets.announcement(),
    }
}

#[napi(js_name = "watchAffected")]
pub fn watch_affected(targets: WatchTargetsJs, changed: Vec<String>) -> Option<Vec<u32>> {
    let config = targets.files.first()?;
    let specs_by_config: Vec<Vec<PathBuf>> =
        targets.specs_by_config.into_iter().map(paths).collect();
    affected_configs(Path::new(config), &specs_by_config, &paths(changed)).map(|indices| {
        indices
            .into_iter()
            .filter_map(|index| u32::try_from(index).ok())
            .collect()
    })
}

fn paths(files: Vec<String>) -> Vec<PathBuf> {
    files.into_iter().map(Into::into).collect()
}

fn displayed(files: &[PathBuf]) -> Vec<String> {
    files
        .iter()
        .map(|file| file.display().to_string())
        .collect()
}

#[napi(object)]
pub struct ConfigEntryJs {
    pub name: Option<String>,
    pub config_json: Option<String>,
}

#[napi(js_name = "configEntries")]
pub fn config_entries(options: ConfigOptionsJs) -> napi::Result<Vec<ConfigEntryJs>> {
    let entries = config_source(options.config_path, options.config_json)
        .entries(options.input.as_deref())
        .map_err(to_napi_err)?;
    Ok(entries
        .into_iter()
        .map(|entry| ConfigEntryJs {
            name: entry.name,
            config_json: match entry.source {
                ConfigSource::Json { json, .. } => Some(json),
                ConfigSource::Path(_) => None,
            },
        })
        .collect())
}

#[napi(js_name = "watchChanged")]
pub fn watch_changed(files: Vec<String>) -> String {
    changed_line(&paths(files))
}

fn deliver<T: 'static + napi::bindgen_prelude::ToNapiValue>(
    callback: &ThreadsafeFunction<T, Unknown<'static>, T, napi::Status, false>,
    payload: T,
    what: &str,
) {
    let status = callback.call(payload, ThreadsafeFunctionCallMode::NonBlocking);
    if status != napi::Status::Ok {
        eprintln!("error: could not report {what} to specmint: {status}");
    }
}

#[napi]
pub struct Watcher {
    inner: Option<specmint::watch::Watcher>,
}

#[napi]
impl Watcher {
    #[napi(constructor)]
    pub fn new(
        on_change: ThreadsafeFunction<
            Vec<String>,
            Unknown<'static>,
            Vec<String>,
            napi::Status,
            false,
        >,
        on_error: ThreadsafeFunction<String, Unknown<'static>, String, napi::Status, false>,
    ) -> napi::Result<Self> {
        let inner = specmint::watch::Watcher::new(DEBOUNCE, move |event| match event {
            WatchEvent::Changed(changed) => {
                deliver(&on_change, displayed(&changed), "a file change");
            }
            WatchEvent::Failed(text) => deliver(&on_error, text, "a watch error"),
        })
        .map_err(to_napi_err)?;
        Ok(Self { inner: Some(inner) })
    }

    #[napi]
    pub fn watch(&mut self, files: Vec<String>) -> napi::Result<()> {
        let files = paths(files);
        match &mut self.inner {
            Some(inner) => inner.watch(&files).map_err(to_napi_err),
            None => Err(napi::Error::from_reason("the watcher is closed")),
        }
    }

    #[napi]
    pub fn run_failed(&self) {
        if let Some(inner) = &self.inner {
            inner.run_failed();
        }
    }

    #[napi]
    pub fn close(&mut self) {
        self.inner = None;
    }
}
