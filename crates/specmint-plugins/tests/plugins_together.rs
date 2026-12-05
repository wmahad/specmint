use serde_json::json;
use specmint::adapter::SpecFilter;
use specmint::config::Filter;
use specmint::testing::{FILTERS, PARITY, TINY, assert_imports_resolve, config, files, spec};
use specmint_plugins::{FakerPlugin, MswPlugin, TsPlugin, ZodPlugin};

#[test]
fn an_include_by_tag_leaves_every_plugins_files_without_the_filtered_types() {
    let include: Vec<Filter> =
        serde_json::from_value(json!([{ "type": "tag", "pattern": "pets" }])).unwrap();
    let spec = SpecFilter::new(&include, &[]).unwrap().apply(spec(FILTERS));
    let cfg = config(json!({
        "plugins": { "ts": true, "faker": true, "msw": { "parser": "faker" }, "zod": true }
    }));
    let files = files(
        &[&TsPlugin, &FakerPlugin, &MswPlugin, &ZodPlugin],
        &spec,
        &cfg,
    );

    for (path, contents) in &files {
        for filtered in ["Order", "Inventory", "Unused"] {
            assert!(!contents.contains(filtered), "{path} mentions `{filtered}`");
        }
    }
    assert!(files["types.ts"].contains("Category"));
    assert_imports_resolve(&files, &["factories.ts", "handlers.ts"]);
}

#[test]
fn factories_and_handlers_only_import_names_their_dependencies_export() {
    for (fixture, yaml) in [("tiny", TINY), ("parity", PARITY)] {
        for parser in ["faker", "data"] {
            let cfg = config(json!({
                "naming": { "overrides": [{
                    "match": { "kind": "operationId", "pattern": "." },
                    "operation": { "prefix": "Api", "suffix": "Op" }
                }] },
                "plugins": {
                    "ts": { "output": { "path": "api-types.ts" } },
                    "faker": { "output": { "path": "fake-data.ts" } },
                    "msw": { "parser": parser }
                }
            }));
            let files = files(&[&TsPlugin, &FakerPlugin, &MswPlugin], &spec(yaml), &cfg);

            let handlers = &files["handlers.ts"];
            assert!(
                handlers.contains("from './api-types'"),
                "{fixture}/{parser}"
            );
            assert!(
                handlers.contains(" Api"),
                "{fixture}/{parser}: rename applied"
            );
            assert_imports_resolve(&files, &["fake-data.ts", "handlers.ts"]);
        }
    }
}

#[test]
fn handlers_use_the_success_status_the_types_plugin_picks() {
    let spec = spec(
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /jobs:
    post:
      operationId: startJob
      responses:
        "200": { description: done, content: { application/json: { schema: { type: string } } } }
        "202": { description: queued, content: { application/json: { schema: { type: integer } } } }
"#,
    );
    let files = files(&[&TsPlugin, &MswPlugin], &spec, &config(json!({})));
    let (types, handlers) = (&files["types.ts"], &files["handlers.ts"]);

    let alias_status = regex::Regex::new(r"export type StartJobMutationResponse = StartJob(\w+);")
        .unwrap()
        .captures(types)
        .unwrap_or_else(|| panic!("no success alias:\n{types}"))[1]
        .to_string();
    let handler_status =
        regex::Regex::new(r"startJobHandler\.success = startJobHandler\.response\[(\w+)\];")
            .unwrap()
            .captures(handlers)
            .unwrap_or_else(|| panic!("no success helper:\n{handlers}"))[1]
            .to_string();

    assert_eq!(alias_status, "200");
    assert_eq!(handler_status, alias_status);
}

#[test]
fn plugin_naming_options_rename_what_each_plugin_writes_and_importers_follow() {
    let cfg = config(json!({ "plugins": {
        "faker": {
            "naming": { "prefix": "make", "suffix": "Fake" },
            "overrides": [{
                "match": { "kind": "schemaName", "pattern": "^Pet$" },
                "naming": { "prefix": "build" }
            }]
        },
        "msw": {
            "parser": "faker",
            "handlers": true,
            "naming": { "case": "PascalCase", "suffix": "Msw" },
            "overrides": [{
                "match": { "kind": "operationId", "pattern": "^getPet$" },
                "naming": { "prefix": "msw", "suffix": "" }
            }]
        },
        "zod": { "naming": { "case": "PascalCase", "suffix": "Zod" } }
    } }));
    let files = files(
        &[&TsPlugin, &FakerPlugin, &MswPlugin, &ZodPlugin],
        &spec(TINY),
        &cfg,
    );

    let factories = &files["factories.ts"];
    assert!(
        factories.contains("export function buildPetFake("),
        "{factories}"
    );
    assert!(
        factories.contains("export function makeErrorFake("),
        "{factories}"
    );
    assert!(!factories.contains("function create"), "{factories}");

    let handlers = &files["handlers.ts"];
    assert!(
        handlers.contains("export function ListPetsMsw("),
        "{handlers}"
    );
    assert!(
        handlers.contains("export function mswGetPet("),
        "{handlers}"
    );
    assert!(
        handlers.contains("makeListPetsQueryResponseFake"),
        "{handlers}"
    );
    assert!(
        handlers.contains("    mswGetPet(undefined, options),"),
        "{handlers}"
    );

    let zod = &files["zod.ts"];
    assert!(zod.contains("export const PetZod ="), "{zod}");

    assert_imports_resolve(&files, &["factories.ts", "handlers.ts"]);
}
