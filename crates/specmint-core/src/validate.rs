use std::path::Path;

use crate::adapter::{Diagnostic, parse_and_validate};
use crate::config::{CacheConfig, Config, Validation};
use crate::error::{Error, Result};
use crate::generate::ConfigSource;
use crate::source::SourceLoader;

pub struct ValidateOptions {
    pub config: Option<ConfigSource>,
    pub input: Option<String>,
}

#[derive(Debug)]
pub struct ValidateReport {
    pub input: String,
    pub problems: Vec<Diagnostic>,
}

impl ValidateReport {
    pub fn is_valid(&self) -> bool {
        self.problems.is_empty()
    }
}

pub fn validate(opts: ValidateOptions) -> Result<ValidateReport> {
    if opts.input.as_deref().is_some_and(|i| i.trim().is_empty()) {
        return Err(Error::config("the input argument must not be empty"));
    }
    let (input, cache) = match &opts.config {
        Some(source) => {
            let (mut config, config_path) = match source {
                ConfigSource::Path(path) => (Config::load(path)?, path),
                ConfigSource::Json { json, path } => (Config::from_json_str(json)?, path),
            };
            config.resolve_paths(config_path.parent().unwrap_or(Path::new("")));
            (opts.input.unwrap_or(config.input), config.cache)
        }
        None => match opts.input {
            Some(input) => (
                input,
                CacheConfig {
                    dir: std::env::temp_dir().join("specmint-validate"),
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
    let (_, problems) = parse_and_validate(&schema.bytes, Validation::Warn)?;
    Ok(ValidateReport { input, problems })
}
