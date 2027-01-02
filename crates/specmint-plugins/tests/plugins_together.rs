use serde_json::json;
use specmint::adapter::SpecFilter;
use specmint::config::Filter;
use specmint::testing::{FILTERS, PARITY, TINY, assert_imports_resolve, config, files, spec};
use specmint_plugins::{ClientPlugin, FakerPlugin, MswPlugin, TsPlugin, ZodPlugin};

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

    let alias_status = regex::Regex::new(r"export type StartJobResponse = StartJobStatus(\w+);")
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
        factories.contains("export function buildPetFake<"),
        "{factories}"
    );
    assert!(
        factories.contains("export function makeErrorFake<"),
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
    assert!(handlers.contains("makeListPetsResponseFake"), "{handlers}");
    assert!(
        handlers.contains("    mswGetPet(undefined, options),"),
        "{handlers}"
    );

    let zod = &files["zod.ts"];
    assert!(zod.contains("export const PetZod ="), "{zod}");

    assert_imports_resolve(&files, &["factories.ts", "handlers.ts"]);
}

#[test]
fn types_factories_and_handlers_share_the_kubb_v5_operation_type_names() {
    let files = files(
        &[&TsPlugin, &FakerPlugin, &MswPlugin],
        &spec(TINY),
        &config(json!({ "plugins": { "msw": { "parser": "faker" } } })),
    );
    let (types, factories, handlers) = (
        &files["types.ts"],
        &files["factories.ts"],
        &files["handlers.ts"],
    );

    for declared in [
        "export type ListPetsQuery = {",
        "export type ListPetsStatus200 = ",
        "export type ListPetsResponse = ListPetsStatus200;",
        "export type CreatePetBody = ",
    ] {
        assert!(types.contains(declared), "missing {declared}:\n{types}");
    }
    for factory in [
        "export function createListPetsStatus200",
        "export function createListPetsResponse",
        "export function createCreatePetBody",
    ] {
        assert!(
            factories.contains(&format!("{factory}("))
                || factories.contains(&format!("{factory}<")),
            "missing {factory}:\n{factories}"
        );
    }
    assert!(
        handlers.contains("HandlerInput<ListPetsResponse, "),
        "{handlers}"
    );
    assert!(handlers.contains("createListPetsResponse"), "{handlers}");
    assert_imports_resolve(&files, &["factories.ts", "handlers.ts"]);
}

#[test]
fn an_operation_type_that_collides_with_a_schema_name_is_declared_once() {
    let files = files(
        &[&TsPlugin, &FakerPlugin, &MswPlugin],
        &spec(
            r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /things:
    get:
      operationId: getThing
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { $ref: "#/components/schemas/GetThingResponse" } } }
    post:
      operationId: addThing
      requestBody:
        content: { application/json: { schema: { type: string } } }
      responses:
        "201": { description: ok, content: { application/json: { schema: { type: string } } } }
components:
  schemas:
    GetThingResponse: { type: object, properties: { id: { type: string } } }
    AddThingBody: { type: string }
"##,
        ),
        &config(json!({ "plugins": { "msw": { "parser": "faker" } } })),
    );
    let (types, handlers) = (&files["types.ts"], &files["handlers.ts"]);

    for name in ["GetThingResponse", "AddThingBody"] {
        assert_eq!(
            types.matches(&format!("export type {name} =")).count(),
            1,
            "{name} declared more than once:\n{types}"
        );
    }
    assert!(
        types.contains("export type AddThingBody_2 = string;"),
        "{types}"
    );
    assert!(
        handlers.contains("HandlerInput<GetThingStatus200, 200>"),
        "{handlers}"
    );
    assert_imports_resolve(&files, &["factories.ts", "handlers.ts"]);
}

#[test]
fn factories_handlers_and_zod_follow_every_enum_style() {
    for style in ["enum", "constEnum", "literal", "inlineLiteral", "asConst"] {
        let cfg = config(json!({
            "plugins": {
                "ts": { "enum": { "type": style, "constCasing": "pascalCase", "typeSuffix": "Value" } },
                "faker": true, "msw": { "parser": "faker" }, "zod": true
            }
        }));
        let files = files(
            &[&TsPlugin, &FakerPlugin, &MswPlugin, &ZodPlugin],
            &spec(TINY),
            &cfg,
        );
        assert_imports_resolve(&files, &["factories.ts", "handlers.ts", "zod.ts"]);
    }
}

#[test]
fn inline_operation_types_are_written_where_factories_handlers_and_the_client_use_them() {
    let cfg = config(json!({
        "plugins": {
            "ts": { "operations": "inline" },
            "faker": true, "msw": { "parser": "faker" }, "client": true
        }
    }));
    let files = files(
        &[&TsPlugin, &FakerPlugin, &MswPlugin, &ClientPlugin],
        &spec(TINY),
        &cfg,
    );
    let (types, factories, handlers, client) = (
        &files["types.ts"],
        &files["factories.ts"],
        &files["handlers.ts"],
        &files["clients/createPet.ts"],
    );
    assert!(!types.contains("CreatePet"), "{types}");
    assert!(
        factories.contains("\ntype CreatePetStatus201 = types.Pet;")
            && factories.contains("\ntype CreatePetBody = {"),
        "{factories}"
    );
    assert!(
        handlers.contains("\ntype CreatePetStatus201 = types.Pet;"),
        "{handlers}"
    );
    assert!(
        client.contains("\ntype CreatePetOptions = {")
            && client.contains("\ntype CreatePetResponses = {"),
        "{client}"
    );
    for (file, import) in [
        (factories, "import type * as types from './types';"),
        (handlers, "import type * as types from './types';"),
        (client, "import type * as types from '../types';"),
    ] {
        assert!(file.contains(import), "{file}");
        assert!(!file.contains("} from './types'") && !file.contains("} from '../types'"));
    }
}
