use std::path::PathBuf;

use crate::adapter::{SpecNote, SpecProblem, parse_and_validate};
use crate::config::{CacheConfig, Validation};
use crate::error::{Error, Result};
use crate::generate::{ConfigSource, checked_input};
use crate::source::SourceLoader;

pub struct ValidateOptions {
    pub config: Option<ConfigSource>,
    pub input: Option<String>,
    pub cache_dir_without_config: PathBuf,
}

#[derive(Debug)]
pub struct ValidateReport {
    pub input: String,
    pub problems: Vec<SpecProblem>,
    pub notes: Vec<SpecNote>,
}

impl ValidateReport {
    pub fn is_valid(&self) -> bool {
        self.problems.is_empty()
    }
}

pub fn validate(opts: ValidateOptions) -> Result<ValidateReport> {
    let (input, cache) = match &opts.config {
        Some(source) => {
            let config = source.load(opts.input)?;
            (config.input, config.cache)
        }
        None => match checked_input(opts.input)? {
            Some(input) => (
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
    let (_, findings) = parse_and_validate(&schema.bytes, Validation::Warn)?;
    Ok(ValidateReport {
        input: input.to_string(),
        problems: findings.problems,
        notes: findings.notes,
    })
}
