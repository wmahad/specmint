mod discriminator;
mod filter;
mod model;
mod parse;
mod validate;

pub use discriminator::{MemberTag, declared_property, fixed_values, propagate_discriminators};
pub use filter::SpecFilter;
pub use model::*;
pub use parse::{parse_and_validate, parse_openapi};
pub(crate) use validate::operation_location;
pub use validate::{
    SpecFindings, SpecNote, SpecProblem, naming_problems, problems_message, validate_openapi,
};

use sha2::{Digest, Sha256};

impl ParsedSpec {
    pub fn content_hash(&self) -> String {
        crate::source::hex_encode(Sha256::digest(
            serde_json::to_vec(self).expect("a parsed spec serializes to JSON"),
        ))
    }
}
