use std::collections::BTreeMap;

use crate::adapter::{ParsedSpec, apply_adapter_options, parse_openapi, propagate_discriminators};
use crate::config::Config;
use crate::plugin::{
    Plugin, naming_for, run_plugin_as_written_with_naming, run_plugin_with_naming,
};

pub const TINY: &str = include_str!("../tests/fixtures/tiny.openapi.yaml");
pub const PARITY: &str = include_str!("../tests/fixtures/parity.openapi.yaml");
pub const FORMATS: &str = include_str!("../tests/fixtures/formats.openapi.yaml");
pub const FILTERS: &str = include_str!("../tests/fixtures/filters.openapi.yaml");
pub const PETSTORE: &str = include_str!("../tests/fixtures/petstore.openapi.yaml");
pub const AWKWARD_NAMES: &str = include_str!("../tests/fixtures/awkward-names.openapi.yaml");
pub const DISCRIMINATORS: &str = include_str!("../tests/fixtures/discriminators.openapi.yaml");
pub const DISCRIMINATOR_EDGES: &str =
    include_str!("../tests/fixtures/discriminator-edges.openapi.yaml");

pub fn spec(yaml: &str) -> ParsedSpec {
    parse_openapi(yaml.as_bytes()).unwrap()
}

pub fn propagated_spec(yaml: &str) -> ParsedSpec {
    propagate_discriminators(spec(yaml))
}

pub fn adapted_spec(yaml: &str, config: &Config) -> ParsedSpec {
    apply_adapter_options(spec(yaml), &config.adapter)
        .unwrap()
        .0
}

pub fn config(json: serde_json::Value) -> Config {
    Config::for_plugins(json).unwrap()
}

pub fn files(
    plugins: &[&dyn Plugin],
    spec: &ParsedSpec,
    config: &Config,
) -> BTreeMap<String, String> {
    let naming = naming_for(plugins.iter().copied(), config, spec).unwrap();
    let mut files = BTreeMap::new();
    for plugin in plugins {
        for file in run_plugin_with_naming(*plugin, config, spec, &naming).unwrap() {
            files.insert(
                file.relative_path.to_string_lossy().replace('\\', "/"),
                file.contents,
            );
        }
    }
    files
}

pub fn written_files(
    plugins: &[&dyn Plugin],
    spec: &ParsedSpec,
    config: &Config,
) -> BTreeMap<String, String> {
    let naming = naming_for(plugins.iter().copied(), config, spec).unwrap();
    let mut files = BTreeMap::new();
    for plugin in plugins {
        for file in run_plugin_as_written_with_naming(*plugin, config, spec, &naming).unwrap() {
            files.insert(
                file.relative_path.to_string_lossy().replace('\\', "/"),
                file.contents,
            );
        }
    }
    files
}

pub fn one_file(plugin: &dyn Plugin, spec: &ParsedSpec, config: &Config) -> String {
    let files = files(&[plugin], spec, config);
    assert_eq!(files.len(), 1, "{} wrote {:?}", plugin.name(), files.keys());
    files.into_values().next().unwrap()
}

pub fn one_file_with_defaults(plugin: &dyn Plugin, yaml: &str) -> String {
    one_file(plugin, &spec(yaml), &config(serde_json::json!({})))
}

pub fn assert_imports_resolve(files: &BTreeMap<String, String>, importers: &[&str]) {
    let import_re = regex::Regex::new(r"import (?:type )?\{([^}]*)\} from '\./([^']+)';").unwrap();
    let export_re = regex::Regex::new(
        r"(?m)^export (?:type|interface|const enum|enum|const|function|async function) ([A-Za-z0-9_$]+)",
    )
    .unwrap();
    let mut checked = 0;
    for importer in importers {
        let contents = &files[*importer];
        for import in import_re.captures_iter(contents) {
            let target = format!("{}.ts", &import[2]);
            let target_contents = files
                .get(&target)
                .unwrap_or_else(|| panic!("{importer} imports {target} but it was not written"));
            let exported: std::collections::HashSet<&str> = export_re
                .captures_iter(target_contents)
                .map(|c| c.get(1).unwrap().as_str())
                .collect();
            for name in import[1]
                .split(',')
                .map(str::trim)
                .filter(|n| !n.is_empty())
            {
                assert!(
                    exported.contains(name),
                    "{importer} imports `{name}` from {target}, which does not export it",
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 0, "no relative imports found in {importers:?}");
}
