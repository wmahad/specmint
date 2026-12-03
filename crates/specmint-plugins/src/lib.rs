use specmint::plugin::Plugin;

pub use specmint_plugin_faker::FakerPlugin;
pub use specmint_plugin_msw::MswPlugin;
pub use specmint_plugin_ts::TsPlugin;
pub use specmint_plugin_zod::ZodPlugin;

pub fn builtin() -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(TsPlugin),
        Box::new(FakerPlugin),
        Box::new(MswPlugin),
        Box::new(ZodPlugin),
    ]
}
