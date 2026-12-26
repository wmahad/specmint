use std::collections::BTreeMap;

use serde_json::{Value, json};
use specmint::testing::{adapted_spec, config, files};
use specmint_plugins::{ClientPlugin, FakerPlugin, MswPlugin, TsPlugin, ZodPlugin};

const SPEC: &str = r##"
openapi: 3.0.3
info: { title: mapping, version: "1" }
servers:
  - url: https://{region}.example.com/v1
    variables:
      region: { default: eu, enum: [eu, us] }
paths:
  /pets/{pet_id}:
    get:
      operationId: getPet
      parameters:
        - { name: pet_id, in: path, required: true, schema: { type: integer, format: int64 } }
        - { name: kind, in: query, schema: { type: string, enum: [cat, dog] } }
      responses:
        "200":
          description: ok
          content:
            application/json: { schema: { $ref: "#/components/schemas/Pet" } }
            application/xml: { schema: { type: string } }
        "204": { description: gone }
        default:
          description: error
          content:
            application/json: { schema: { $ref: "#/components/schemas/Problem" } }
components:
  schemas:
    Pet:
      type: object
      required: [id, born]
      properties:
        id: { type: integer, format: int64, minimum: 1 }
        count: { type: integer, format: int32 }
        born: { type: string, format: date-time }
        day: { type: string, format: date }
        status: { type: string, enum: [alive, dead] }
        extra: {}
        bag: { type: object, additionalProperties: true }
        friends: { type: array, items: { $ref: "#/components/schemas/Pet" } }
    Problem:
      type: object
      properties:
        at: { type: string, format: date-time }
"##;

fn generate(adapter: Value) -> BTreeMap<String, String> {
    let cfg = config(json!({
        "adapter": adapter,
        "plugins": { "ts": true, "faker": true, "msw": { "parser": "faker" }, "zod": true, "client": true }
    }));
    let spec = adapted_spec(SPEC, &cfg);
    files(
        &[
            &TsPlugin,
            &FakerPlugin,
            &MswPlugin,
            &ZodPlugin,
            &ClientPlugin,
        ],
        &spec,
        &cfg,
    )
}

fn assert_has(files: &BTreeMap<String, String>, file: &str, needles: &[&str]) {
    let contents = &files[file];
    for needle in needles {
        assert!(
            contents.contains(needle),
            "{file} lacks {needle:?}:\n{contents}"
        );
    }
}

fn assert_lacks(files: &BTreeMap<String, String>, file: &str, needles: &[&str]) {
    let contents = &files[file];
    for needle in needles {
        assert!(
            !contents.contains(needle),
            "{file} has {needle:?}:\n{contents}"
        );
    }
}

#[test]
fn date_type_string_keeps_iso_strings_everywhere() {
    let files = generate(json!({}));
    assert_has(&files, "types.ts", &["born: string;", "day?: string;"]);
    assert_has(
        &files,
        "zod.ts",
        &[
            "born: z.iso.datetime({ offset: true })",
            "day: z.iso.date()",
        ],
    );
    assert_has(
        &files,
        "factories.ts",
        &["born: faker.date.anytime({ refDate: '2025-01-01T00:00:00.000Z' }).toISOString()"],
    );
    assert!(!files.contains_key(".specmint/revivers.ts"));
    assert_lacks(&files, "clients/getPet.ts", &["revive"]);
}

#[test]
fn date_type_date_makes_date_times_dates_in_every_plugin() {
    let files = generate(json!({ "dateType": "date" }));
    assert_has(&files, "types.ts", &["born: Date;", "day?: string;"]);
    assert_has(
        &files,
        "zod.ts",
        &[
            "born: z.pipe(z.transform((value) => typeof value === 'string' ? new Date(value) : value), z.date())",
            "day: z.iso.date()",
        ],
    );
    assert_has(
        &files,
        "factories.ts",
        &["born: faker.date.anytime({ refDate: '2025-01-01T00:00:00.000Z' }),"],
    );
    assert_has(
        &files,
        ".specmint/revivers.ts",
        &[
            "export function revivePet(value: unknown): unknown {\n  return fields(value, { born: (v) => toDate(v), friends: (v) => items(v, (v) => revivePet(v)) });\n}",
            "export function reviveProblem(value: unknown): unknown {\n  return fields(value, { at: (v) => toDate(v) });\n}",
        ],
    );
    assert_has(
        &files,
        "clients/getPet.ts",
        &[
            "import * as specmintRevivers from '../.specmint/revivers';",
            "revive: (status, data) => (status === 200 ? specmintRevivers.revivePet(data) : specmintRevivers.reviveProblem(data)),",
        ],
    );
}

#[test]
fn integer_type_number_keeps_int64_a_number() {
    let files = generate(json!({ "integerType": "number" }));
    assert_has(&files, "types.ts", &["id: number;", "pet_id: number;"]);
    assert_has(&files, "zod.ts", &["id: z.int().min(1)"]);
    assert_has(&files, "factories.ts", &["id: faker.number.int({ min: 1"]);
    assert_lacks(&files, "handlers.ts", &["bigintJson"]);
}

#[test]
fn integer_type_bigint_makes_int64_a_bigint_in_every_plugin() {
    let files = generate(json!({ "integerType": "bigint" }));
    assert_has(
        &files,
        "types.ts",
        &["id: bigint;", "count?: number;", "pet_id: bigint;"],
    );
    assert_has(
        &files,
        "zod.ts",
        &[
            "id: z.pipe(z.transform((value) => (typeof value === 'number' && Number.isInteger(value)) || (typeof value === 'string' && /^-?\\d+$/.test(value)) ? BigInt(value) : value), z.bigint().min(1n))",
            "count: z.int()",
        ],
    );
    assert_has(
        &files,
        "factories.ts",
        &["id: faker.number.bigInt({ min: 1n, max: 1000001n })"],
    );
    assert_has(
        &files,
        "handlers.ts",
        &[
            "function bigintJson(body: unknown, init: ResponseInit): Response {",
            "bigintJson(body, { status: 200 })",
        ],
    );
    assert_lacks(&files, "handlers.ts", &["HttpResponse.json("]);
    assert_has(&files, ".specmint/revivers.ts", &["id: (v) => toBigInt(v)"]);
    assert_lacks(&files, ".specmint/revivers.ts", &["toDate(v)"]);
}

#[test]
fn unknown_and_empty_schema_types_choose_unknown_or_any() {
    let files = generate(json!({}));
    assert_has(
        &files,
        "types.ts",
        &[
            "extra?: unknown;",
            "bag?: unknown;",
            "export type GetPetStatus204 = unknown;",
        ],
    );
    assert_has(&files, "zod.ts", &[".catchall(z.unknown())"]);

    let files = generate(json!({ "unknownType": "any" }));
    assert_has(
        &files,
        "types.ts",
        &[
            "extra?: any;",
            "bag?: any;",
            "export type GetPetStatus204 = any;",
        ],
    );
    assert_has(&files, "zod.ts", &[".catchall(z.any())"]);

    let files = generate(json!({ "unknownType": "any", "emptySchemaType": "unknown" }));
    assert_has(
        &files,
        "types.ts",
        &["extra?: any;", "export type GetPetStatus204 = unknown;"],
    );

    let files = generate(json!({ "emptySchemaType": "any" }));
    assert_has(
        &files,
        "types.ts",
        &["extra?: unknown;", "export type GetPetStatus204 = any;"],
    );
}

#[test]
fn content_type_narrows_types_and_responses() {
    let files = generate(json!({}));
    assert_has(&files, "types.ts", &["GetPetStatus200Xml = string"]);
    let files = generate(json!({ "contentType": "application/json" }));
    assert_lacks(&files, "types.ts", &["Xml"]);
    assert_has(&files, "types.ts", &["'200': GetPetStatus200;"]);
}

#[test]
fn root_enums_are_shared_by_every_plugin() {
    let files = generate(json!({ "enums": "root" }));
    assert_has(
        &files,
        "types.ts",
        &[
            "export const petStatusEnum = {",
            "status?: PetStatusEnumKey;",
            "kind?: GetPetKindEnumKey;",
        ],
    );
    assert_has(
        &files,
        "zod.ts",
        &["export const petStatusEnumSchema = z.enum(['alive', 'dead']);"],
    );
    assert_has(
        &files,
        "factories.ts",
        &["export function createPetStatusEnum("],
    );
}

#[test]
fn camel_case_path_params_rename_code_but_not_requests() {
    let files = generate(json!({ "pathParamsCasing": "camelcase" }));
    assert_has(&files, "types.ts", &["petId: number;"]);
    assert_lacks(&files, "types.ts", &["pet_id"]);
    assert_has(&files, "clients/getPet.ts", &["url: '/pets/{petId}',"]);
    assert_has(&files, "handlers.ts", &["/pets/:petId`"]);
}

#[test]
fn server_becomes_the_default_base_url_of_the_client_and_handlers() {
    let files = generate(json!({}));
    assert_has(
        &files,
        ".specmint/config.ts",
        &["export const defaultConfig: ClientConfig = {};"],
    );
    assert_has(
        &files,
        "handlers.ts",
        &["${options?.baseURL ?? '*'}/pets/:pet_id"],
    );

    let files = generate(json!({ "server": { "variables": { "region": "us" } } }));
    assert_has(
        &files,
        ".specmint/config.ts",
        &[
            "export const defaultConfig: ClientConfig = {\n  baseURL: 'https://us.example.com/v1',\n};",
        ],
    );
    assert_has(
        &files,
        "handlers.ts",
        &[
            "${options?.baseURL ?? 'https://us.example.com/v1'}/pets/:pet_id",
            "getPetHandler.path = 'https://us.example.com/v1/pets/:pet_id';",
        ],
    );
}

#[test]
fn plugin_base_urls_win_over_the_server() {
    let cfg = config(json!({
        "adapter": { "server": {} },
        "plugins": {
            "ts": true,
            "msw": { "baseURL": "http://localhost:4000" },
            "client": { "baseURL": "/proxy" }
        }
    }));
    let spec = adapted_spec(SPEC, &cfg);
    let files = files(&[&TsPlugin, &MswPlugin, &ClientPlugin], &spec, &cfg);
    assert_has(&files, ".specmint/config.ts", &["baseURL: '/proxy',"]);
    assert_has(
        &files,
        "handlers.ts",
        &["'http://localhost:4000'}/pets/:pet_id"],
    );
}

#[test]
fn zod_date_coercion_without_date_type_is_reported() {
    use specmint::plugin::{Plugin, PluginContext, naming_for};
    let warnings = |adapter: Value| {
        let cfg = config(
            json!({ "adapter": adapter, "plugins": { "zod": { "coercion": { "dates": true } } } }),
        );
        let spec = adapted_spec(SPEC, &cfg);
        let naming = naming_for([&ZodPlugin as &dyn Plugin], &cfg, &spec).unwrap();
        ZodPlugin
            .warnings(
                &PluginContext {
                    config: &cfg,
                    naming: &naming,
                    spec: &spec,
                },
                &["zod"],
            )
            .unwrap()
    };
    let reported = warnings(json!({}));
    assert!(
        reported
            .iter()
            .any(|w| w.contains("zod.coercion.dates coerces only values typed Date")),
        "{reported:?}"
    );
    assert!(
        warnings(json!({ "dateType": "date" }))
            .iter()
            .all(|w| !w.contains("coercion.dates"))
    );
}
