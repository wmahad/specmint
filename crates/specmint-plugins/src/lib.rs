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

pub fn config_schema() -> serde_json::Value {
    let mut generator = schemars::SchemaGenerator::default();
    let mut root = generator.root_schema_for::<specmint::Config>();
    let plugins: serde_json::Map<String, serde_json::Value> = builtin()
        .iter()
        .map(|plugin| {
            let options = plugin.options_schema(&mut generator);
            let switch = serde_json::json!({ "anyOf": [{ "type": "boolean" }, options] });
            (plugin.name().to_string(), switch)
        })
        .collect();
    root.insert(
        "$defs".into(),
        serde_json::to_value(generator.definitions()).unwrap(),
    );
    let mut schema = root.to_value();
    schema["$defs"]
        .as_object_mut()
        .unwrap()
        .remove("PluginsConfig");
    schema["properties"]["plugins"] = serde_json::json!({
        "type": "object",
        "properties": plugins,
        "additionalProperties": false,
    });
    schema
}
