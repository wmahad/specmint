use std::collections::BTreeMap;

use serde_json::json;
use specmint::config::{BarrelType, RootBarrel};
use specmint::plugin::{Emitted, Plugin};
use specmint::testing::{PETSTORE, TINY, config, emitted, spec};
use specmint_plugins::{ClientPlugin, FakerPlugin, MswPlugin, TsPlugin, ZodPlugin};

const ALL: [&dyn Plugin; 5] = [
    &TsPlugin,
    &FakerPlugin,
    &MswPlugin,
    &ZodPlugin,
    &ClientPlugin,
];

fn run(yaml: &str, plugins: serde_json::Value, root: Option<BarrelType>) -> Emitted {
    let mut cfg = config(json!({ "plugins": plugins }));
    cfg.output.barrel = RootBarrel(root);
    let on: Vec<&dyn Plugin> = ALL
        .into_iter()
        .filter(|plugin| cfg.plugins.is_on(plugin.name()))
        .collect();
    emitted(&on, &spec(yaml), &cfg, false).unwrap()
}

fn files(emitted: &Emitted) -> BTreeMap<String, String> {
    emitted
        .files
        .iter()
        .map(|file| {
            (
                file.relative_path.to_string_lossy().replace('\\', "/"),
                file.contents.clone(),
            )
        })
        .collect()
}

fn every_plugin() -> serde_json::Value {
    json!({ "ts": true, "faker": true, "msw": true, "zod": true, "client": true })
}

#[test]
fn without_a_root_barrel_only_the_client_folder_gets_its_default_named_barrel() {
    let emitted = run(TINY, every_plugin(), None);
    let files = files(&emitted);
    assert!(!files.contains_key("index.ts"));
    assert!(files["clients/index.ts"].contains("export { createPet } from './createPet';"));
    assert!(emitted.warnings.is_empty(), "{:?}", emitted.warnings);
}

#[test]
fn a_named_root_barrel_re_exports_single_file_plugins_directly_and_the_client_through_its_barrel() {
    let emitted = run(TINY, every_plugin(), Some(BarrelType::Named));
    let files = files(&emitted);
    let root = &files["index.ts"];
    let mut sources: Vec<&str> = root
        .lines()
        .filter_map(|line| line.split(" from ").nth(1))
        .collect();
    sources.dedup();
    assert_eq!(
        sources,
        [
            "'./types';",
            "'./factories';",
            "'./handlers';",
            "'./zod';",
            "'./clients/index';",
        ]
    );
    assert!(
        root.contains("export type { AccountTypeEnumKey, "),
        "{root}"
    );
    assert!(root.contains(", createPet, "), "{root}");
    assert!(
        root.contains("export { getPet, listPets, defaultTransport, "),
        "{root}"
    );
    assert!(!files.contains_key("types/index.ts"));
    assert_eq!(
        emitted.warnings,
        [
            "`createPet` is exported by both factories.ts and clients/createPet.ts, so barrels re-export the one from factories.ts"
        ]
    );
}

#[test]
fn an_all_root_barrel_writes_export_star_and_names_the_kept_export_of_a_duplicate() {
    let emitted = run(TINY, every_plugin(), Some(BarrelType::All));
    let files = files(&emitted);
    assert_eq!(
        files["index.ts"],
        "export * from './types';
export * from './factories';
export * from './handlers';
export * from './zod';
export * from './clients/index';
export { createPet } from './factories';
"
    );
    assert_eq!(emitted.warnings.len(), 1, "{:?}", emitted.warnings);
}

#[test]
fn a_plugins_own_barrel_wins_over_the_root_one() {
    let emitted = run(
        TINY,
        json!({ "ts": true, "client": { "output": { "path": "clients", "barrel": { "type": "all" } } } }),
        Some(BarrelType::Named),
    );
    let files = files(&emitted);
    assert!(files["clients/index.ts"].starts_with("export * from './createPet';\n"));
    assert!(
        files["index.ts"].contains("export { createPet, getPet, listPets"),
        "{}",
        files["index.ts"]
    );
}

#[test]
fn a_plugin_without_its_own_barrel_takes_the_root_type() {
    let emitted = run(
        TINY,
        json!({ "ts": true, "client": true }),
        Some(BarrelType::All),
    );
    let files = files(&emitted);
    assert!(files["clients/index.ts"].starts_with("export * from './createPet';\n"));
}

#[test]
fn a_plugin_with_barrel_false_gets_no_barrel_and_is_left_out_of_the_root_barrel() {
    let emitted = run(
        TINY,
        json!({
            "ts": { "output": { "path": "types.ts", "barrel": false } },
            "faker": true,
            "client": { "output": { "path": "clients", "barrel": false } }
        }),
        Some(BarrelType::Named),
    );
    let files = files(&emitted);
    assert!(!files.contains_key("clients/index.ts"));
    assert!(!files["index.ts"].contains("./types"));
    assert!(!files["index.ts"].contains("./clients"));
    assert!(files["index.ts"].contains("from './factories';"));
}

#[test]
fn nested_or_namespace_on_a_single_file_plugin_is_reported() {
    let emitted = run(
        TINY,
        json!({ "ts": { "output": { "path": "types.ts", "barrel": { "type": "named", "namespace": true } } } }),
        Some(BarrelType::Named),
    );
    assert_eq!(
        emitted.warnings,
        [
            "plugins.ts.output.barrel sets nested or namespace, but ts writes a single file, so it has no folder barrels"
        ]
    );
}

#[test]
fn a_client_writing_to_the_output_root_is_listed_in_the_root_barrel_directly() {
    let emitted = run(
        PETSTORE,
        json!({ "ts": true, "client": { "output": { "path": "." } } }),
        Some(BarrelType::Named),
    );
    let files = files(&emitted);
    let root = &files["index.ts"];
    assert!(
        root.contains("export { getPetById } from './getPetById';"),
        "{root}"
    );
    assert!(
        root.contains("export { defaultTransport, createClient"),
        "{root}"
    );
    assert!(!root.contains("./.specmint/types'"), "{root}");
    assert_eq!(
        files
            .keys()
            .filter(|path| path.ends_with("index.ts"))
            .count(),
        1
    );
}

#[test]
fn a_barrel_on_a_path_a_plugin_writes_is_an_error() {
    let mut cfg = config(json!({ "plugins": { "ts": { "output": { "path": "index.ts" } } } }));
    cfg.output.barrel = RootBarrel(Some(BarrelType::Named));
    let error = emitted(&[&TsPlugin], &spec(TINY), &cfg, false)
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("ts writes index.ts, which the root barrel also writes"),
        "{error}"
    );
}

#[test]
fn barrels_carry_the_banner_of_their_plugin_and_the_root_barrel_the_output_banner() {
    let mut cfg = config(json!({
        "plugins": { "ts": true, "client": { "output": { "path": "clients", "banner": "// client" } } }
    }));
    cfg.output.barrel = RootBarrel(Some(BarrelType::Named));
    cfg.output.banner_and_footer.banner = Some("// root".to_string());
    let emitted = emitted(&[&TsPlugin, &ClientPlugin], &spec(TINY), &cfg, true).unwrap();
    let files = files(&emitted);
    assert!(files["clients/index.ts"].starts_with("// client\nexport {"));
    assert!(files["index.ts"].starts_with("// root\nexport {"));
}

#[test]
fn the_barrel_option_is_rejected_with_unknown_keys_or_values() {
    for (raw, message) in [
        (
            json!({ "type": "named", "nested": true }),
            "unknown field `nested`",
        ),
        (json!({ "type": "flat" }), "unknown variant `flat`"),
        (json!(true), "expected false or"),
    ] {
        let error = serde_json::from_value::<specmint::config::OutputConfig>(
            json!({ "path": "gen", "barrel": raw }),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains(message), "{error}");
    }
    let error = config(json!({
        "plugins": { "client": { "output": { "path": "clients", "barrel": { "type": "named", "deep": true } } } }
    }))
    .plugins
    .output("client")
    .unwrap_err()
    .to_string();
    assert!(error.contains("unknown field `deep`"), "{error}");
}

#[test]
fn barrels_are_written_with_the_plugin_files_and_a_skipped_run_needs_them_and_repeats_their_warnings()
 {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("generated");
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../specmint-core/tests/fixtures/tiny.openapi.yaml");
    let config_path = dir.path().join("specmint.config.json");
    std::fs::write(
        &config_path,
        json!({
            "input": fixture,
            "cache": { "dir": dir.path().join("cache") },
            "output": { "path": out, "barrel": { "type": "named" } },
            "plugins": { "ts": true, "faker": true, "client": true }
        })
        .to_string(),
    )
    .unwrap();
    let run = || {
        specmint::generate(specmint::GenerateOptions {
            config: specmint::ConfigSource::Path(config_path.clone()),
            input: None,
            plugins: specmint_plugins::builtin(),
            mode: None,
            plugin_filter: None,
            force: false,
            write_schema: None,
        })
        .unwrap()
    };
    let duplicate = "warning: `createPet` is exported by both factories.ts and clients/createPet.ts, so barrels re-export the one from factories.ts";

    let first = run();
    assert!(!first.skipped);
    assert!(first.written.contains(&out.join("index.ts")));
    assert!(first.written.contains(&out.join("clients/index.ts")));
    assert!(
        std::fs::read_to_string(out.join("index.ts"))
            .unwrap()
            .starts_with("// @ts-nocheck\n")
    );
    assert!(first.findings().contains(&duplicate.to_string()));

    let second = run();
    assert!(second.skipped);
    assert!(second.findings().contains(&duplicate.to_string()));

    std::fs::remove_file(out.join("index.ts")).unwrap();
    let third = run();
    assert!(!third.skipped);
    assert!(out.join("index.ts").is_file());
}
