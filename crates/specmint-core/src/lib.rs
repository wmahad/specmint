pub mod adapter;
pub mod config;
pub mod error;
pub mod generate;
pub mod naming;
pub mod plugin;
pub mod plugins;
pub mod source;
pub mod write;

pub use config::Config;
pub use error::{Error, Result};
pub use generate::{ConfigSource, GenerateOptions, generate};
