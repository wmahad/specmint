use specmint::plugin::Plugin;

pub use specmint_plugin_client::ClientPlugin;
pub use specmint_plugin_faker::FakerPlugin;
pub use specmint_plugin_msw::MswPlugin;
pub use specmint_plugin_react_query::ReactQueryPlugin;
pub use specmint_plugin_ts::TsPlugin;
pub use specmint_plugin_vue_query::VueQueryPlugin;
pub use specmint_plugin_zod::ZodPlugin;

pub fn builtin() -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(TsPlugin),
        Box::new(FakerPlugin),
        Box::new(MswPlugin),
        Box::new(ZodPlugin),
        Box::new(ClientPlugin),
        Box::new(ReactQueryPlugin),
        Box::new(VueQueryPlugin),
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
        serde_json::to_value(generator.definitions()).expect("schema definitions are plain JSON"),
    );
    let mut schema = root.to_value();
    schema["$defs"]
        .as_object_mut()
        .expect("root_schema_for writes $defs as an object")
        .shift_remove("PluginsConfig");
    schema["properties"]["plugins"] = serde_json::json!({
        "type": "object",
        "properties": plugins,
        "additionalProperties": false,
    });
    without_null(&mut schema);
    schema
}

fn without_null(schema: &mut serde_json::Value) {
    match schema {
        serde_json::Value::Object(map) => {
            if map.get("default") == Some(&serde_json::Value::Null) {
                map.shift_remove("default");
            }
            if let Some(serde_json::Value::Array(types)) = map.get_mut("type") {
                types.retain(|t| t != "null");
                if let [only] = types.as_slice() {
                    let only = only.clone();
                    map.insert("type".into(), only);
                }
            }
            if let Some(serde_json::Value::Array(choices)) = map.get_mut("anyOf") {
                choices.retain(|choice| choice != &serde_json::json!({ "type": "null" }));
                if let [only] = choices.as_slice() {
                    let only = only.clone();
                    map.shift_remove("anyOf");
                    if let serde_json::Value::Object(fields) = only {
                        map.extend(fields);
                    }
                }
            }
            map.values_mut().for_each(without_null);
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(without_null),
        _ => {}
    }
}
