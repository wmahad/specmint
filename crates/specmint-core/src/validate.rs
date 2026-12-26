use std::path::PathBuf;

use crate::adapter::{
    SpecFindings, SpecNote, SpecProblem, apply_adapter_options, naming_notes, parse_and_validate,
};
use crate::config::{CacheConfig, Config, Validation};
use crate::error::{Error, Result};
use crate::generate::{ConfigSource, checked_input, findings_lines};
use crate::naming::Naming;
use crate::plugin::{Plugin, PluginContext, PluginRegistry};
use crate::source::SourceLoader;

pub struct ValidateOptions {
    pub config: Option<ConfigSource>,
    pub input: Option<String>,
    pub cache_dir_without_config: PathBuf,
    pub plugins: Vec<Box<dyn Plugin>>,
}

#[derive(Debug)]
pub struct ValidateReport {
    pub input: String,
    pub problems: Vec<SpecProblem>,
    pub notes: Vec<SpecNote>,
    pub warnings: Vec<String>,
}

impl ValidateReport {
    pub fn findings(&self) -> Vec<String> {
        findings_lines("error", &self.problems, &self.warnings, &self.notes)
    }

    pub fn is_valid(&self) -> bool {
        self.problems.is_empty()
    }
}

pub fn validate(opts: ValidateOptions) -> Result<ValidateReport> {
    let (config, input, cache) = match &opts.config {
        Some(source) => {
            let config = source.load(opts.input)?;
            let (input, cache) = (config.input.clone(), config.cache.clone());
            (Some(config), input, cache)
        }
        None => match checked_input(opts.input)? {
            Some(input) => (
                None,
                input,
                CacheConfig {
                    dir: opts.cache_dir_without_config,
                    ..CacheConfig::default()
                },
            ),
            None => {
                return Err(Error::config(
                    "no spec to validate: pass an input or a config with one",
                ));
            }
        },
    };
    let schema = SourceLoader::new(&cache)?.load(&input, false)?;
    let (spec, mut findings) = parse_and_validate(&schema.bytes, Validation::Warn)?;
    let warnings = match &config {
        Some(config) => {
            let spec = config.spec_filter()?.apply(spec);
            let (spec, mut adapted) = apply_adapter_options(spec, &config.adapter)?;
            findings.origins.locate(&mut adapted);
            findings.merge(adapted);
            let registry = PluginRegistry::new(opts.plugins)?;
            let selection = registry.select(config, None, None)?;
            let naming = registry.naming(config, &spec, &selection)?;
            note_renames(&mut findings, &naming);
            selection.warnings(&PluginContext {
                config,
                naming: &naming,
                spec: &spec,
            })?
        }
        None => {
            let registry = PluginRegistry::new(opts.plugins)?;
            let every_plugin: serde_json::Map<String, serde_json::Value> = registry
                .names()
                .map(|name| (name.to_string(), serde_json::Value::Bool(true)))
                .collect();
            let defaults = Config::for_plugins(serde_json::json!({ "plugins": every_plugin }))?;
            let selection = registry.select(&defaults, None, None)?;
            let naming = registry.naming(&defaults, &spec, &selection)?;
            note_renames(&mut findings, &naming);
            Vec::new()
        }
    };
    Ok(ValidateReport {
        input: input.to_string(),
        problems: findings.problems,
        notes: findings.notes,
        warnings,
    })
}

fn note_renames(findings: &mut SpecFindings, naming: &Naming) {
    let mut renames = SpecFindings {
        notes: naming_notes(naming),
        ..SpecFindings::default()
    };
    findings.origins.locate(&mut renames);
    findings.merge(renames);
}
