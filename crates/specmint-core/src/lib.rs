pub mod adapter;
pub mod banner;
pub mod barrel;
pub mod config;
pub mod cycles;
pub mod error;
pub mod generate;
pub mod input;
mod location;
pub mod naming;
pub mod passes;
pub mod plugin;
pub mod report;
pub mod source;
#[cfg(feature = "testing")]
pub mod testing;
pub mod validate;
pub mod watch;
pub mod write;

pub use config::Config;
pub use error::{Error, Result};
pub use generate::{ConfigEntry, ConfigSource, GenerateOptions, generate, name_prefix};
