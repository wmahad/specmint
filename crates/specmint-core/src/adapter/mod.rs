mod all_of;
mod discriminator;
mod filter;
mod lift;
mod model;
mod object_limits;
mod options;
mod parse;
mod reuse;
mod scope;
mod swagger;
mod validate;

pub use discriminator::{
    MemberTag, declared_property, fixed_values, object_allows_null, propagate_discriminators,
};
pub use filter::SpecFilter;
pub use model::*;
pub use options::{apply_adapter_options, without_default_port};
pub use parse::{parse_and_validate, parse_openapi};
pub use validate::{
    SpecFindings, SpecNote, SpecProblem, naming_findings, operation_location, problems_message,
    validate_openapi,
};

use sha2::{Digest, Sha256};

impl ParsedSpec {
    pub fn content_hash(&self) -> String {
        crate::source::hex_encode(Sha256::digest(
            serde_json::to_vec(self).expect("a parsed spec serializes to JSON"),
        ))
    }
}
