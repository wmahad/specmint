mod cycles;
mod factories;
mod faker_expr;
mod msw;
mod types;
mod zod;

use crate::plugin::Plugin;

pub use factories::{FactoriesOptions, FactoriesPlugin, FactoryNames};
pub use msw::{HandlerNames, MswOptions, MswParser, MswPlugin};
pub use types::{
    EnumStyle, ObjectSyntax, OperationTypeNames, TypeStyles, TypesOptions, TypesOverride,
    TypesPlugin,
};
pub use zod::{ZodOptions, ZodPlugin};

fn relative_import(file: &str) -> String {
    format!("./{}", file.trim_end_matches(".ts"))
}

pub fn builtin() -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(TypesPlugin),
        Box::new(FactoriesPlugin),
        Box::new(MswPlugin),
        Box::new(ZodPlugin),
    ]
}
