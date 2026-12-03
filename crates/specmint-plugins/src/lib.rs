use specmint::plugin::Plugin;

pub use specmint_plugin_faker::FactoriesPlugin;
pub use specmint_plugin_msw::MswPlugin;
pub use specmint_plugin_ts::TypesPlugin;
pub use specmint_plugin_zod::ZodPlugin;

pub fn builtin() -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(TypesPlugin),
        Box::new(FactoriesPlugin),
        Box::new(MswPlugin),
        Box::new(ZodPlugin),
    ]
}
