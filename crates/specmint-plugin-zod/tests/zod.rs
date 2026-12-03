use serde_json::json;
use specmint::testing::{FORMATS, TINY, config, one_file, one_file_with_defaults, spec};
use specmint_plugin_zod::ZodPlugin;

const EVERY_FORMAT: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Event:
      type: object
      required: [id, contact, site, link, startsAt, day, at, count, cancelledAt]
      properties:
        id: { type: string, format: uuid }
        contact: { type: string, format: email }
        site: { type: string, format: uri }
        link: { type: string, format: url }
        startsAt: { type: string, format: date-time }
        day: { type: string, format: date }
        at: { type: string, format: time }
        count: { type: integer }
        cancelledAt: { type: string, format: date-time, nullable: true }
"##;

#[test]
fn writes_a_schema_per_component() {
    let zod = one_file_with_defaults(&ZodPlugin, TINY);
    assert!(zod.contains("export const petSchema"));
    assert!(zod.contains("export const accountTypeEnumSchema"));
}

#[test]
fn inferred_types_are_off_by_default() {
    let zod = one_file_with_defaults(&ZodPlugin, TINY);
    assert!(!zod.contains("export type"), "{zod}");
    assert!(!zod.contains("z.infer"), "{zod}");
}

#[test]
fn inferred_types_take_kubbs_schema_type_suffix() {
    let zod = one_file(
        &ZodPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "zod": { "inferred": true } } })),
    );
    assert!(
        zod.contains("export type PetSchemaType = z.infer<typeof petSchema>;"),
        "{zod}"
    );
    assert!(!zod.contains("FromZod"), "{zod}");
}

#[test]
fn imports_the_zod_namespace_from_zod_by_default() {
    let zod = one_file_with_defaults(&ZodPlugin, TINY);
    assert!(zod.starts_with("import * as z from 'zod';\n"), "{zod}");
}

#[test]
fn import_path_zod_mini_changes_the_import() {
    let zod = one_file(
        &ZodPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "zod": { "importPath": "zod/mini" } } })),
    );
    assert!(zod.starts_with("import * as z from 'zod/mini';\n"), "{zod}");
    assert!(!zod.contains("from 'zod';"), "{zod}");
}

#[test]
fn an_import_path_of_your_own_module_imports_z_by_name() {
    let zod = one_file(
        &ZodPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "zod": { "importPath": "@/lib/zod" } } })),
    );
    assert!(zod.starts_with("import { z } from '@/lib/zod';\n"), "{zod}");
}

#[test]
fn imports_nothing_from_types_so_it_runs_with_types_off() {
    let zod = one_file_with_defaults(&ZodPlugin, TINY);
    assert!(!zod.contains("./types"), "{zod}");
}

#[test]
fn string_formats_use_zod_v4_top_level_validators() {
    let zod = one_file_with_defaults(&ZodPlugin, EVERY_FORMAT);
    for field in [
        "id: z.uuid(),",
        "contact: z.email(),",
        "site: z.url(),",
        "link: z.url(),",
        "startsAt: z.iso.datetime({ offset: true })",
        "day: z.iso.date(),",
        "cancelledAt: z.iso.datetime({ offset: true }).nullable(),",
    ] {
        assert!(
            zod.contains(&format!("  {field}")),
            "missing {field}:\n{zod}"
        );
    }
    assert!(!zod.contains("z.string()."), "{zod}");
}

#[test]
fn time_strings_stay_plain_because_z_iso_time_rejects_an_offset() {
    let zod = one_file_with_defaults(&ZodPlugin, EVERY_FORMAT);
    assert!(zod.contains("  at: z.string(),"), "{zod}");
    assert!(!zod.contains("z.iso.time()"), "{zod}");
}

#[test]
fn integers_use_zod_v4_z_int() {
    let zod = one_file_with_defaults(&ZodPlugin, EVERY_FORMAT);
    assert!(zod.contains("  count: z.int(),"), "{zod}");
    assert!(!zod.contains("z.number().int()"), "{zod}");
}

#[test]
fn date_time_strings_use_a_valid_options_object() {
    let zod = one_file_with_defaults(&ZodPlugin, FORMATS);
    assert!(
        zod.contains("startsAt: z.iso.datetime({ offset: true })"),
        "date-time should use a single-brace options object:\n{zod}"
    );
    assert!(
        !zod.contains("{{"),
        "zod output must not contain doubled braces:\n{zod}"
    );
}

#[test]
fn recursive_zod_schemas_reach_their_cycle_through_getters_so_types_are_inferred() {
    let zod = one_file_with_defaults(
        &ZodPlugin,
        r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Tree:
      type: object
      required: [name]
      properties:
        name: { type: string }
        children: { type: array, items: { $ref: "#/components/schemas/Tree" } }
        owner: { $ref: "#/components/schemas/Owner" }
    Owner:
      type: object
      properties:
        id: { type: string }
    Node:
      type: object
      properties:
        child: { $ref: "#/components/schemas/NodeChild" }
    NodeChild:
      type: object
      properties:
        parent: { $ref: "#/components/schemas/Node" }
"##,
    );

    assert!(
        zod.contains("  get children() { return z.array(treeSchema).optional(); }"),
        "{zod}"
    );
    assert!(zod.contains("  name: z.string(),"), "{zod}");
    assert!(
        zod.contains("  owner: z.lazy(() => ownerSchema).optional()"),
        "{zod}"
    );
    assert!(
        zod.contains("  get child() { return nodeChildSchema.optional(); }"),
        "{zod}"
    );
    assert!(
        zod.contains("  get parent() { return nodeSchema.optional(); }"),
        "{zod}"
    );
}

#[test]
fn a_cycle_through_an_array_or_union_component_is_written_out_in_the_getter() {
    let zod = one_file_with_defaults(
        &ZodPlugin,
        r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Tree:
      type: object
      properties:
        forest: { $ref: "#/components/schemas/Forest" }
    Forest:
      type: array
      items: { $ref: "#/components/schemas/Tree" }
    Park:
      type: object
      properties:
        groves: { $ref: "#/components/schemas/Groves" }
    Groves:
      type: array
      items: { $ref: "#/components/schemas/Grove" }
    Grove:
      type: array
      items: { $ref: "#/components/schemas/Park" }
    Shape:
      oneOf:
        - { $ref: "#/components/schemas/Circle" }
        - { $ref: "#/components/schemas/Group" }
    Circle:
      type: object
      properties:
        r: { type: number }
    Group:
      type: object
      properties:
        shape: { $ref: "#/components/schemas/Shape" }
"##,
    );

    assert!(
        zod.contains("  get forest() { return z.array(treeSchema).optional(); }"),
        "{zod}"
    );
    assert!(
        zod.contains("export const forestSchema = z.array(z.lazy(() => treeSchema));"),
        "{zod}"
    );
    assert!(
        zod.contains("  get groves() { return z.array(z.array(parkSchema)).optional(); }"),
        "{zod}"
    );
    assert!(
        zod.contains("  get shape() { return z.union([circleSchema, groupSchema]).optional(); }"),
        "{zod}"
    );
}
