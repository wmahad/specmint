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
    run_in_order(ALL, yaml, plugins, root)
}

fn run_in_order<const N: usize>(
    order: [&dyn Plugin; N],
    yaml: &str,
    plugins: serde_json::Value,
    root: Option<BarrelType>,
) -> Emitted {
    let mut cfg = config(json!({ "plugins": plugins }));
    cfg.output.barrel = RootBarrel(root);
    let on: Vec<&dyn Plugin> = order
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
        root.contains("export { getPet, listPets, createClient, "),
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
    assert!(root.contains("export { createClient, client"), "{root}");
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
            dry_run: false,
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

#[test]
fn a_plugins_own_type_wins_for_its_files_listed_in_the_root_barrel() {
    let all_under_named = run(
        TINY,
        json!({ "ts": true, "client": { "output": { "path": ".", "barrel": { "type": "all" } } } }),
        Some(BarrelType::Named),
    );
    let root = &files(&all_under_named)["index.ts"];
    assert!(root.contains("export * from './createPet';"), "{root}");
    assert!(root.contains("export type { "), "{root}");
    assert!(root.contains("} from './types';"), "{root}");
    assert!(!root.contains("export * from './types';"), "{root}");

    let named_under_all = run(
        TINY,
        json!({ "ts": true, "client": { "output": { "path": ".", "barrel": { "type": "named" } } } }),
        Some(BarrelType::All),
    );
    let root = &files(&named_under_all)["index.ts"];
    assert!(root.contains("export * from './types';"), "{root}");
    assert!(
        root.contains("export { createPet } from './createPet';"),
        "{root}"
    );

    let single_file = run(
        TINY,
        json!({ "ts": { "output": { "path": "types.ts", "barrel": { "type": "all" } } }, "client": true }),
        Some(BarrelType::Named),
    );
    let root = &files(&single_file)["index.ts"];
    assert!(root.contains("export * from './types';"), "{root}");
}

#[test]
fn a_duplicate_listed_by_name_before_an_export_star_is_not_exported_twice() {
    let emitted = run(
        TINY,
        json!({ "faker": true, "ts": true, "client": { "output": { "path": ".", "barrel": { "type": "all" } } } }),
        Some(BarrelType::Named),
    );
    let root = &files(&emitted)["index.ts"];
    assert!(root.contains("export * from './createPet';"), "{root}");
    let by_name: Vec<&str> = root
        .lines()
        .filter(|line| line.contains(" createPet,") || line.contains("{ createPet }"))
        .collect();
    assert_eq!(by_name.len(), 1, "{by_name:?}");
}

#[test]
fn a_barrel_asked_for_on_a_single_file_plugin_without_a_root_barrel_is_reported() {
    let emitted = run(
        TINY,
        json!({ "ts": { "output": { "path": "models/types.ts", "barrel": { "type": "named" } } } }),
        None,
    );
    assert!(!files(&emitted).contains_key("models/index.ts"));
    assert_eq!(
        emitted.warnings,
        [
            "plugins.ts.output.barrel writes nothing, because ts writes a single file, which only a root barrel re-exports; set output.barrel"
        ]
    );
}

#[test]
fn nested_or_namespace_on_a_folder_plugin_without_subfolders_is_reported() {
    let emitted = run(
        TINY,
        json!({ "ts": true, "client": { "output": { "path": "clients", "barrel": { "type": "named", "nested": true, "namespace": true } } } }),
        None,
    );
    assert_eq!(
        emitted.warnings,
        [
            "plugins.client.output.barrel sets nested or namespace, but client writes no subfolders, so its barrel is flat"
        ]
    );
}

fn generate_in(
    dir: &std::path::Path,
    config: serde_json::Value,
) -> specmint::generate::GenerateReport {
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../specmint-core/tests/fixtures/tiny.openapi.yaml");
    let mut config = config;
    config["input"] = json!(fixture);
    config["cache"] = json!({ "dir": dir.join("cache") });
    let config_path = dir.join("specmint.config.json");
    std::fs::write(&config_path, config.to_string()).unwrap();
    specmint::generate(specmint::GenerateOptions {
        config: specmint::ConfigSource::Path(config_path),
        input: None,
        plugins: specmint_plugins::builtin(),
        mode: None,
        plugin_filter: None,
        force: false,
        write_schema: None,
        dry_run: false,
    })
    .unwrap()
}

#[test]
fn a_skipped_run_repeats_the_warnings_of_barrels_that_write_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let config = json!({
        "output": { "path": dir.path().join("generated") },
        "plugins": { "ts": { "output": { "path": "types.ts", "barrel": { "type": "named" } } } }
    });
    let first = generate_in(dir.path(), config.clone());
    let second = generate_in(dir.path(), config);
    assert!(second.skipped);
    assert_eq!(first.warnings.len(), 1, "{:?}", first.warnings);
    assert_eq!(second.warnings, first.warnings);
}

#[test]
fn a_clean_run_removes_the_barrels_that_were_turned_off() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("generated");
    generate_in(
        dir.path(),
        json!({
            "output": { "path": out, "clean": true, "barrel": { "type": "named" } },
            "plugins": { "ts": true, "client": true }
        }),
    );
    assert!(out.join("index.ts").is_file());
    assert!(out.join("clients/index.ts").is_file());

    generate_in(
        dir.path(),
        json!({
            "output": { "path": out, "clean": true },
            "plugins": { "ts": true, "client": { "output": { "path": "clients", "barrel": false } } }
        }),
    );
    assert!(!out.join("index.ts").exists());
    assert!(!out.join("clients/index.ts").exists());
    assert!(out.join("clients/createPet.ts").is_file());
}

const RUNTIME_NAMES: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    get:
      operationId: getA
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { $ref: "#/components/schemas/ValidationError" } } }
components:
  schemas:
    ValidationError:
      type: object
      properties: { message: { type: string } }
    ResponseError:
      type: object
      properties: { message: { type: string } }
"##;

fn exporter<'a>(root: &'a str, name: &str) -> Vec<&'a str> {
    root.lines()
        .filter(|line| line.starts_with("export {"))
        .filter(|line| {
            line.split(['{', '}', ',', ' '])
                .any(|exported| exported == name)
        })
        .filter_map(|line| line.split(" from ").nth(1))
        .collect()
}

#[test]
fn the_root_barrel_keeps_the_client_runtimes_guards_over_zods_type_guards() {
    let plugins = json!({ "ts": true, "zod": { "typeGuards": true }, "client": true });
    let mut reversed = ALL;
    reversed.reverse();
    for (order, barrel) in [
        (ALL, BarrelType::Named),
        (ALL, BarrelType::All),
        (reversed, BarrelType::Named),
        (reversed, BarrelType::All),
    ] {
        let emitted = run_in_order(order, RUNTIME_NAMES, plugins.clone(), Some(barrel));
        let files = files(&emitted);
        let root = &files["index.ts"];
        for name in ["isValidationError", "isResponseError"] {
            assert_eq!(exporter(root, name), ["'./clients/index';"], "{root}");
            assert!(
                emitted.warnings.contains(&format!(
                    "`{name}` is exported by both zod.ts and .specmint/types.ts, so barrels re-export the runtime's from .specmint/types.ts; import the other one from zod.ts"
                )),
                "{:?}",
                emitted.warnings
            );
        }
        assert!(files["zod.ts"].contains("export const isValidationError = "));
        if barrel == BarrelType::Named {
            assert_eq!(exporter(root, "assertValidationError"), ["'./zod';"]);
        }
    }
}

#[test]
fn a_client_written_as_one_file_is_listed_in_the_root_barrel_beside_its_runtime_exports() {
    let client = json!({ "sdk": { "mode": "flat", "name": "petStore" }, "output": { "path": "api/client.ts" } });
    let plugins = json!({ "ts": true, "client": client });
    let alone = files(&run(TINY, plugins.clone(), None));
    assert!(!alone.keys().any(|path| path.ends_with("index.ts")));
    let root = &files(&run(TINY, plugins, Some(BarrelType::Named)))["index.ts"];
    assert!(root.contains("export { PetStore } from './api/client';"));
    assert!(root.contains("isResponseError"));
    assert!(!root.contains(".specmint/serializers"));
}
