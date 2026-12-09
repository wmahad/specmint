use std::sync::Once;

use napi_derive::napi;
use tracing_subscriber::EnvFilter;

use specmint::adapter::Diagnostic;
use specmint::config::GenerateMode;
use specmint::generate::{ConfigSource, GenerateOptions, GenerateReport, LogLevel};
use specmint::validate::{ValidateOptions, ValidateReport};

#[napi(object)]
pub struct GenerateOptionsJs {
    pub config_path: String,
    pub config_json: Option<String>,
    pub input: Option<String>,
    pub mode: Option<String>,
    pub plugins: Option<Vec<String>>,
    pub force: Option<bool>,
    pub log_level: Option<String>,
}

#[napi(object)]
pub struct GenerateReportJs {
    pub written: Vec<String>,
    pub skipped: bool,
    pub spec_hash: String,
    pub from_cache: bool,
    pub summary: String,
    pub warnings: Vec<DiagnosticJs>,
}

#[napi(object)]
pub struct DiagnosticJs {
    pub message: String,
    pub location: String,
    pub text: String,
}

#[napi(object)]
pub struct ValidateOptionsJs {
    pub config_path: Option<String>,
    pub config_json: Option<String>,
    pub input: Option<String>,
}

#[napi(object)]
pub struct ValidateReportJs {
    pub input: String,
    pub valid: bool,
    pub problems: Vec<DiagnosticJs>,
}

fn diagnostic_js(diagnostic: &Diagnostic) -> DiagnosticJs {
    DiagnosticJs {
        text: diagnostic.to_string(),
        message: diagnostic.message.clone(),
        location: diagnostic.location.clone(),
    }
}

fn to_napi_err(err: specmint::Error) -> napi::Error {
    napi::Error::from_reason(err.to_string())
}

fn report_js(report: GenerateReport) -> GenerateReportJs {
    GenerateReportJs {
        summary: report.summary(),
        written: report
            .written
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        skipped: report.skipped,
        spec_hash: report.spec_hash,
        from_cache: report.from_cache,
        warnings: report.warnings.iter().map(diagnostic_js).collect(),
    }
}

fn validate_report_js(report: ValidateReport) -> ValidateReportJs {
    ValidateReportJs {
        valid: report.is_valid(),
        problems: report.problems.iter().map(diagnostic_js).collect(),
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

#[napi]
pub fn generate(options: GenerateOptionsJs) -> napi::Result<GenerateReportJs> {
    let level = match options.log_level.as_deref() {
        Some(level) => LogLevel::parse(level).map_err(napi::Error::from_reason)?,
        None => LogLevel::default(),
    };
    init_logging(level);
    specmint::generate(GenerateOptions {
        config: config_source(options.config_path, options.config_json),
        input: options.input,
        mode: parse_mode(options.mode.as_deref())?,
        plugins: specmint_plugins::builtin(),
        plugin_filter: options.plugins,
        force: options.force.unwrap_or(false),
        write_schema: None,
    })
    .map(report_js)
    .map_err(to_napi_err)
}

#[napi]
pub fn validate(options: ValidateOptionsJs) -> napi::Result<ValidateReportJs> {
    specmint::validate::validate(ValidateOptions {
        config: options
            .config_path
            .map(|path| config_source(path, options.config_json)),
        input: options.input,
    })
    .map(validate_report_js)
    .map_err(to_napi_err)
}
