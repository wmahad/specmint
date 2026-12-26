use std::path::PathBuf;

use crate::adapter::{SpecNote, SpecProblem, naming_problems, parse_and_validate};
use crate::config::{CacheConfig, NamingConfig, Validation};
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
            let registry = PluginRegistry::new(opts.plugins)?;
            let selection = registry.select(config, None, None)?;
            let naming = registry.naming(config, &spec)?;
            findings.problems.extend(naming_problems(&naming));
            selection.warnings(&PluginContext {
                config,
                naming: &naming,
                spec: &spec,
            })?
        }
        None => {
            let naming = Naming::new(NamingConfig::default())?
                .with_schemas(spec.schemas.keys().map(String::as_str));
            findings.problems.extend(naming_problems(&naming));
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
