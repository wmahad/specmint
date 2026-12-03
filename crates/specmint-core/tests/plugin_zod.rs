//! The zod plugin, run on a parsed spec in memory.

mod common;

use common::{FORMATS, TINY, config, one_file, one_file_with_defaults, spec};
use serde_json::json;

#[test]
fn writes_a_schema_per_component_and_inferred_types() {
    let zod = one_file(
        "zod",
        &spec(TINY),
        &config(json!({ "plugins": { "zod": { "inferred": true } } })),
    );
    assert!(zod.contains("export const petSchema"));
    assert!(zod.contains("export const accountTypeEnumSchema"));
    assert!(zod.contains("PetFromZod"));
}

#[test]
fn imports_nothing_from_types_so_it_runs_with_types_off() {
    let zod = one_file_with_defaults("zod", TINY);
    assert!(!zod.contains("./types"), "{zod}");
}

#[test]
fn date_time_strings_use_a_valid_options_object() {
    let zod = one_file_with_defaults("zod", FORMATS);
    assert!(
        zod.contains("startsAt: z.string().datetime({ offset: true })"),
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
        "zod",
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
        "zod",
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

    // The spec from #112.
    assert!(
        zod.contains("  get forest() { return z.array(treeSchema).optional(); }"),
        "{zod}"
    );
    assert!(
        zod.contains("export const forestSchema = z.array(z.lazy(() => treeSchema));"),
        "{zod}"
    );
    // Two array components in a row.
    assert!(
        zod.contains("  get groves() { return z.array(z.array(parkSchema)).optional(); }"),
        "{zod}"
    );
    assert!(
        zod.contains("  get shape() { return z.union([circleSchema, groupSchema]).optional(); }"),
        "{zod}"
    );
}
