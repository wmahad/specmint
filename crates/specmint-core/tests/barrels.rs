use std::collections::BTreeMap;
use std::path::PathBuf;

use pretty_assertions::assert_eq;
use serde_json::json;

use specmint::Config;
use specmint::barrel::{
    BarrelFolder, Barrels, PluginFiles, PluginFolder, build, namespace_name, top_paths,
};
use specmint::config::{BarrelType, ImportExtension, RootBarrel};
use specmint::plugin::OutputFile;

fn file(path: &str, contents: &str) -> OutputFile {
    OutputFile {
        relative_path: PathBuf::from(path),
        contents: contents.to_string(),
    }
}

fn grouped() -> Vec<OutputFile> {
    vec![
        file(
            "api/pet/getPet.ts",
            "import type { Pet } from '../../types';\n\nexport type GetPetResult = Pet;\n\nexport function getPet(): GetPetResult {\n  return { id: 1 };\n}\n",
        ),
        file("api/pet/addPet.ts", "export const addPet = () => 1;\n"),
        file(
            "api/store/getInventory.ts",
            "export async function getInventory() {\n  return 1;\n}\n",
        ),
        file("api/1st/first.ts", "export const first = 1;\n"),
        file("api/shared.ts", "export type Shared = string;\n"),
    ]
}

fn config(api: serde_json::Value, root: Option<BarrelType>) -> Config {
    let mut config = Config::for_plugins(json!({ "plugins": { "api": api } })).unwrap();
    config.output.barrel = RootBarrel(root);
    config
}

fn barrels_of(config: &Config, files: &[OutputFile]) -> Barrels {
    build(
        config,
        &[PluginFiles {
            plugin: "api",
            folder: Some(BarrelFolder::new("api")),
            files,
        }],
    )
    .unwrap()
}

fn by_path(barrels: &Barrels) -> BTreeMap<String, String> {
    barrels
        .files
        .iter()
        .map(|barrel| {
            (
                barrel
                    .file
                    .relative_path
                    .to_string_lossy()
                    .replace('\\', "/"),
                barrel.file.contents.clone(),
            )
        })
        .collect()
}

fn barrels(api: serde_json::Value) -> BTreeMap<String, String> {
    by_path(&barrels_of(&config(api, None), &grouped()))
}

#[test]
fn a_flat_barrel_is_written_in_every_folder_and_lists_every_file_below_it() {
    let files = barrels(json!({ "output": { "path": "api", "barrel": { "type": "named" } } }));
    assert_eq!(
        files.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "api/1st/index.ts",
            "api/index.ts",
            "api/pet/index.ts",
            "api/store/index.ts"
        ]
    );
    assert_eq!(
        files["api/index.ts"],
        "export { first } from './1st/first';
export { addPet } from './pet/addPet';
export { getPet } from './pet/getPet';
export type { GetPetResult } from './pet/getPet';
export type { Shared } from './shared';
export { getInventory } from './store/getInventory';
"
    );
    assert_eq!(
        files["api/pet/index.ts"],
        "export { addPet } from './addPet';
export { getPet } from './getPet';
export type { GetPetResult } from './getPet';
"
    );
}

#[test]
fn an_all_barrel_writes_one_export_star_per_file() {
    let files = barrels(json!({ "output": { "path": "api", "barrel": { "type": "all" } } }));
    assert_eq!(
        files["api/index.ts"],
        "export * from './1st/first';
export * from './pet/addPet';
export * from './pet/getPet';
export * from './shared';
export * from './store/getInventory';
"
    );
}

#[test]
fn a_nested_barrel_lists_its_own_files_and_the_barrels_of_its_subfolders() {
    let named = barrels(
        json!({ "output": { "path": "api", "barrel": { "type": "named", "nested": true } } }),
    );
    assert_eq!(
        named["api/index.ts"],
        "export { first } from './1st/index';
export { addPet, getPet } from './pet/index';
export type { GetPetResult } from './pet/index';
export type { Shared } from './shared';
export { getInventory } from './store/index';
"
    );
    let all = barrels(
        json!({ "output": { "path": "api", "barrel": { "type": "all", "nested": true } } }),
    );
    assert_eq!(
        all["api/index.ts"],
        "export * from './1st/index';
export * from './pet/index';
export * from './shared';
export * from './store/index';
"
    );
    assert_eq!(
        all["api/pet/index.ts"],
        "export * from './addPet';\nexport * from './getPet';\n"
    );
}

#[test]
fn a_namespace_barrel_is_nested_and_exports_each_subfolder_as_a_pascal_case_namespace() {
    let files = barrels(
        json!({ "output": { "path": "api", "barrel": { "type": "named", "namespace": true } } }),
    );
    assert_eq!(
        files["api/index.ts"],
        "export { first } from './1st/index';
export { addPet, getPet } from './pet/index';
export type { GetPetResult } from './pet/index';
export type { Shared } from './shared';
export { getInventory } from './store/index';
export * as _1st from './1st/index';
export * as Pet from './pet/index';
export * as Store from './store/index';
"
    );
    assert_eq!(
        files["api/pet/index.ts"],
        "export { addPet } from './addPet';
export { getPet } from './getPet';
export type { GetPetResult } from './getPet';
"
    );
}

#[test]
fn namespace_names_are_pascal_case_with_an_underscore_before_a_leading_non_letter() {
    for (folder, name) in [
        ("pet", "Pet"),
        ("petService", "PetService"),
        ("pet-service", "PetService"),
        ("store_v2", "StoreV2"),
        ("1st", "_1st"),
        ("2fa-codes", "_2faCodes"),
        ("---", "_"),
    ] {
        assert_eq!(namespace_name(folder), name, "{folder}");
    }
}

#[test]
fn a_name_two_files_export_is_reported_with_both_paths_and_the_first_is_kept() {
    let mut files = grouped();
    files.push(file(
        "api/store/getPet.ts",
        "export function getPet() {\n  return 2;\n}\n\nexport const storeOnly = 1;\n",
    ));
    let named = barrels_of(
        &config(
            json!({ "output": { "path": "api", "barrel": { "type": "named" } } }),
            None,
        ),
        &files,
    );
    assert_eq!(
        named.warnings,
        [
            "`getPet` is exported by both api/pet/getPet.ts and api/store/getPet.ts, so barrels re-export the one from api/pet/getPet.ts"
        ]
    );
    let top = &by_path(&named)["api/index.ts"];
    assert!(
        top.contains("export { getPet } from './pet/getPet';"),
        "{top}"
    );
    assert!(
        top.contains("export { storeOnly } from './store/getPet';"),
        "{top}"
    );

    let all = barrels_of(
        &config(
            json!({ "output": { "path": "api", "barrel": { "type": "all" } } }),
            None,
        ),
        &files,
    );
    assert_eq!(all.warnings, named.warnings);
    let top = &by_path(&all)["api/index.ts"];
    assert!(top.contains("export * from './store/getPet';"), "{top}");
    assert!(
        top.ends_with("export { getPet } from './pet/getPet';\n"),
        "{top}"
    );
}

#[test]
fn a_namespace_with_the_name_of_an_export_is_reported_and_left_out() {
    let mut files = grouped();
    files.push(file("api/pet.ts", "export const Pet = 1;\n"));
    let barrels = barrels_of(
        &config(
            json!({ "output": { "path": "api", "barrel": { "type": "named", "namespace": true } } }),
            None,
        ),
        &files,
    );
    assert!(
        barrels.warnings.contains(&"the namespace `Pet` for api/pet/index.ts has the name of an export of api/pet.ts, so api/index.ts keeps the export and leaves the namespace out".to_string()),
        "{:?}",
        barrels.warnings
    );
    assert!(!by_path(&barrels)["api/index.ts"].contains("export * as Pet "));
}

#[test]
fn files_that_export_nothing_are_reported_and_left_out() {
    let files = vec![
        file("api/empty.ts", ""),
        file("api/effects.ts", "import './polyfill';\nconsole.log(1);\n"),
        file("api/only.ts", "export const only = 1;\n"),
    ];
    let barrels = barrels_of(
        &config(
            json!({ "output": { "path": "api", "barrel": { "type": "named" } } }),
            None,
        ),
        &files,
    );
    assert_eq!(
        barrels.warnings,
        [
            "api/effects.ts exports nothing, so api/index.ts leaves it out",
            "api/empty.ts exports nothing, so api/index.ts leaves it out",
        ]
    );
    assert_eq!(
        by_path(&barrels)["api/index.ts"],
        "export { only } from './only';\n"
    );
}

#[test]
fn a_barrel_with_nothing_to_export_is_still_a_module() {
    let barrels = barrels_of(
        &config(
            json!({ "output": { "path": "api", "barrel": { "type": "named" } } }),
            None,
        ),
        &[],
    );
    assert_eq!(by_path(&barrels)["api/index.ts"], "export {};\n");
}

#[test]
fn barrel_imports_carry_the_import_extension() {
    let mut config = config(
        json!({ "output": { "path": "api", "barrel": { "type": "all", "nested": true } } }),
        None,
    );
    config.output.extension.ts = ImportExtension::Js;
    let files = by_path(&barrels_of(&config, &grouped()));
    assert!(files["api/index.ts"].contains("export * from './pet/index.js';"));
}

#[test]
fn a_star_export_of_another_package_is_re_exported_whole_and_reported() {
    let files = vec![file("api/zod.ts", "export * from 'zod';\n")];
    let barrels = barrels_of(
        &config(
            json!({ "output": { "path": "api", "barrel": { "type": "named" } } }),
            None,
        ),
        &files,
    );
    assert_eq!(
        by_path(&barrels)["api/index.ts"],
        "export * from './zod';\n"
    );
    assert_eq!(
        barrels.warnings,
        [
            "api/zod.ts re-exports everything from zod, which specmint did not write, so api/index.ts re-exports api/zod.ts with export * and cannot check it for duplicate names"
        ]
    );
}

#[test]
fn the_expected_files_hold_each_top_barrel_and_the_root_barrel() {
    let plugins = [
        ("api", Some(BarrelFolder::new("api"))),
        ("off", Some(BarrelFolder::new("off"))),
        ("single", None),
    ]
    .map(|(plugin, folder)| PluginFolder { plugin, folder });
    let mut config = Config::for_plugins(json!({
        "plugins": { "api": true, "off": { "output": { "path": "off", "barrel": false } }, "single": true }
    }))
    .unwrap();
    assert_eq!(
        top_paths(&config, &plugins).unwrap(),
        [PathBuf::from("api/index.ts")]
    );
    config.output.barrel = RootBarrel(Some(BarrelType::Named));
    assert_eq!(
        top_paths(&config, &plugins).unwrap(),
        [PathBuf::from("api/index.ts"), PathBuf::from("index.ts")]
    );
}

#[test]
fn a_default_export_named_in_a_list_is_reported_and_not_re_exported() {
    let files = vec![file(
        "api/a.ts",
        "const a = 1;\nexport const b = 2;\nexport { a as default };\n",
    )];
    let barrels = barrels_of(
        &config(
            json!({ "output": { "path": "api", "barrel": { "type": "named" } } }),
            None,
        ),
        &files,
    );
    assert_eq!(
        by_path(&barrels)["api/index.ts"],
        "export { b } from './a';\n"
    );
    assert_eq!(
        barrels.warnings,
        ["api/a.ts has a default export, which barrels do not re-export"]
    );
}
