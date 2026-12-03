//! Runs built-in plugins on a parsed spec in memory: no config files, no disk,
//! no network.

#![allow(dead_code)]

use std::collections::BTreeMap;

use specmint::adapter::{ParsedSpec, parse_openapi};
use specmint::config::Config;
use specmint::plugin::run_plugin;
use specmint::plugins;

pub const TINY: &str = include_str!("../fixtures/tiny.openapi.yaml");
pub const PARITY: &str = include_str!("../fixtures/parity.openapi.yaml");
pub const FORMATS: &str = include_str!("../fixtures/formats.openapi.yaml");

pub fn spec(yaml: &str) -> ParsedSpec {
    parse_openapi(yaml.as_bytes()).unwrap()
}

/// A config with `naming` and `plugins` from `json`.
pub fn config(json: serde_json::Value) -> Config {
    Config::for_plugins(json).unwrap()
}

/// The files the named plugins write, keyed by path.
pub fn files(names: &[&str], spec: &ParsedSpec, config: &Config) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    for name in names {
        let plugin = plugins::builtin()
            .into_iter()
            .find(|p| p.name() == *name)
            .unwrap_or_else(|| panic!("no plugin `{name}`"));
        for file in run_plugin(plugin.as_ref(), config, spec).unwrap() {
            files.insert(
                file.relative_path.to_string_lossy().replace('\\', "/"),
                file.contents,
            );
        }
    }
    files
}

/// The one file the named plugin writes.
pub fn one_file(name: &str, spec: &ParsedSpec, config: &Config) -> String {
    let files = files(&[name], spec, config);
    assert_eq!(files.len(), 1, "{name} wrote {:?}", files.keys());
    files.into_values().next().unwrap()
}

/// The one file the named plugin writes for `yaml` with no options set.
pub fn one_file_with_defaults(name: &str, yaml: &str) -> String {
    one_file(name, &spec(yaml), &config(serde_json::json!({})))
}

/// Every relative import in `importers` points at one of `files` that exports
/// each imported name.
pub fn assert_imports_resolve(files: &BTreeMap<String, String>, importers: &[&str]) {
    let import_re = regex::Regex::new(r"import (?:type )?\{([^}]*)\} from '\./([^']+)';").unwrap();
    let export_re = regex::Regex::new(
        r"(?m)^export (?:type|interface|enum|const|function|async function) ([A-Za-z0-9_$]+)",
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
