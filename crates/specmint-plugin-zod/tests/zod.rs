use serde_json::json;
use specmint::testing::{
    AWKWARD_NAMES, DISCRIMINATORS, TINY, config, files, one_file, one_file_with_defaults,
    propagated_spec, spec,
};
use specmint_plugin_ts::TsPlugin;
use specmint_plugin_zod::{ZodOptions, ZodPlugin};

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
        "cancelledAt: z.iso.datetime({ offset: true }).nullable()\n",
    ] {
        assert!(
            zod.contains(&format!("  {field}")),
            "missing {field}:\n{zod}"
        );
    }
    assert!(!zod.contains("z.string()."), "{zod}");
    assert!(!zod.contains("{{"), "{zod}");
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
        zod.contains(
            "  get shape() { return z.union([circleSchema.strict(), groupSchema]).optional(); }"
        ),
        "{zod}"
    );
}

const CYCLES_WITHOUT_OBJECTS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Forest:
      type: array
      items: { $ref: "#/components/schemas/Forest" }
    Json:
      oneOf:
        - { type: string }
        - { $ref: "#/components/schemas/JsonList" }
    JsonList:
      type: array
      items: { $ref: "#/components/schemas/Json" }
    Tree:
      type: object
      properties:
        woods: { $ref: "#/components/schemas/Woods" }
    Woods:
      type: array
      items: { $ref: "#/components/schemas/Tree" }
    Nest:
      type: array
      items:
        type: object
        properties:
          nest: { $ref: "#/components/schemas/Nest" }
    Bag:
      type: array
      items:
        oneOf:
          - { $ref: "#/components/schemas/Bag" }
          - { $ref: "#/components/schemas/Leaf" }
          - { type: string, enum: [a, b] }
    Leaf:
      type: object
      properties:
        id: { type: integer }
"##;

#[test]
fn a_cycle_with_no_object_on_it_writes_its_own_types_when_the_ts_plugin_is_off() {
    let zod = one_file_with_defaults(&ZodPlugin, CYCLES_WITHOUT_OBJECTS);

    for line in [
        "import * as z from 'zod';\n\ntype Forest = Forest[];\ntype Json = string | JsonList;\ntype JsonList = Json[];\ntype Bag = (Bag | z.infer<typeof leafSchema> | 'a' | 'b')[];\n\n",
        "export const forestSchema: z.ZodType<Forest> = z.array(z.lazy(() => forestSchema));",
        "export const jsonSchema: z.ZodType<Json> = z.union([z.string(), z.lazy(() => jsonListSchema)]);",
        "export const jsonListSchema: z.ZodType<JsonList> = z.array(z.lazy(() => jsonSchema));",
        "export const treeSchema = z.object({",
        "export const woodsSchema = z.array(z.lazy(() => treeSchema));",
        "export const nestSchema = z.array(z.object({",
        "export const leafSchema = z.object({",
    ] {
        assert!(zod.contains(line), "missing {line}:\n{zod}");
    }
    assert!(!zod.contains("import type"), "{zod}");
    assert!(!zod.contains("type Tree "), "{zod}");
}

#[test]
fn a_cycle_with_no_object_on_it_imports_its_types_when_the_ts_plugin_is_on() {
    let config = specmint::Config::from_json_str(
        &json!({
            "input": "spec.yaml",
            "output": { "path": "gen", "extension": { ".ts": ".js" } },
            "plugins": { "ts": { "output": { "path": "models.ts" } }, "zod": true }
        })
        .to_string(),
    )
    .unwrap();
    let files = files(
        &[&TsPlugin, &ZodPlugin],
        &spec(CYCLES_WITHOUT_OBJECTS),
        &config,
    );
    let zod = &files["zod.ts"];

    assert!(
        zod.contains("import type { Forest, Json, JsonList, Bag } from './models.js';\n"),
        "{zod}"
    );
    assert!(
        zod.contains("export const forestSchema: z.ZodType<Forest> = "),
        "{zod}"
    );
    assert!(!zod.contains("type Forest ="), "{zod}");
}

#[test]
fn a_cycle_with_no_object_on_it_is_annotated_as_a_zod_mini_type_for_zod_mini() {
    let zod = one_file(
        &ZodPlugin,
        &spec(CYCLES_WITHOUT_OBJECTS),
        &config(json!({ "plugins": { "zod": { "importPath": "zod/mini" } } })),
    );
    assert!(
        zod.contains(
            "export const forestSchema: z.ZodMiniType<Forest> = z.array(z.lazy(() => forestSchema));"
        ),
        "{zod}"
    );
}

const CONSTRAINTS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Slug: { type: string, minLength: 3, maxLength: 8, pattern: "^[a-z/]+$" }
    Code: { type: string, pattern: "^\\d+'$" }
    Score: { type: number, minimum: 0.5, maximum: 10 }
    Open: { type: number, minimum: 0, exclusiveMinimum: true, maximum: 1, exclusiveMaximum: true }
    Count: { type: integer, minimum: 1, maximum: 5, nullable: true }
    Tags: { type: array, minItems: 1, maxItems: 2, items: { type: string } }
    Form:
      type: object
      required: [id, name, age, at]
      properties:
        id: { type: string, format: uuid }
        name: { type: string, minLength: 2 }
        age: { type: integer, minimum: 0 }
        ratio: { type: number }
        at: { type: string, format: date-time }
"##;

fn zod_with(yaml: &str, options: serde_json::Value) -> String {
    one_file(
        &ZodPlugin,
        &spec(yaml),
        &config(json!({ "plugins": { "zod": options } })),
    )
}

#[test]
fn a_pattern_is_written_as_a_regex_literal() {
    let zod = zod_with(CONSTRAINTS, json!({}));
    assert!(
        zod.contains("export const codeSchema = z.string().regex(/^\\d+'$/);"),
        "{zod}"
    );
}

#[test]
fn a_slash_in_a_character_class_is_left_as_written_in_the_regex_literal() {
    let zod = zod_with(CONSTRAINTS, json!({}));
    assert!(zod.contains(".regex(/^[a-z/]+$/)"), "{zod}");
}

#[test]
fn string_lengths_are_written_as_min_and_max() {
    let zod = zod_with(CONSTRAINTS, json!({}));
    assert!(
        zod.contains("export const slugSchema = z.string().min(3).max(8).regex("),
        "{zod}"
    );
    assert!(zod.contains("  name: z.string().min(2),"), "{zod}");
}

#[test]
fn minimum_and_maximum_are_written_as_min_and_max() {
    let zod = zod_with(CONSTRAINTS, json!({}));
    assert!(
        zod.contains("export const scoreSchema = z.number().min(0.5).max(10);"),
        "{zod}"
    );
    assert!(
        zod.contains("export const countSchema = z.int().min(1).max(5).nullable();"),
        "{zod}"
    );
}

#[test]
fn exclusive_bounds_are_written_as_gt_and_lt() {
    let zod = zod_with(CONSTRAINTS, json!({}));
    assert!(
        zod.contains("export const openSchema = z.number().gt(0).lt(1);"),
        "{zod}"
    );
}

#[test]
fn array_item_counts_are_written_as_min_and_max() {
    let zod = zod_with(CONSTRAINTS, json!({}));
    assert!(
        zod.contains("export const tagsSchema = z.array(z.string()).min(1).max(2);"),
        "{zod}"
    );
}

#[test]
fn regex_type_constructor_writes_a_regexp_from_a_string() {
    let zod = zod_with(CONSTRAINTS, json!({ "regexType": "constructor" }));
    assert!(
        zod.contains("export const codeSchema = z.string().regex(new RegExp('^\\\\d+\\'$'));"),
        "{zod}"
    );
    assert!(!zod.contains("/)"), "{zod}");
}

#[test]
fn guid_type_guid_writes_z_guid_for_uuid_strings() {
    let zod = zod_with(CONSTRAINTS, json!({ "guidType": "guid" }));
    assert!(zod.contains("  id: z.guid(),"), "{zod}");
    let zod = zod_with(CONSTRAINTS, json!({}));
    assert!(zod.contains("  id: z.uuid(),"), "{zod}");
}

#[test]
fn coercion_is_off_by_default() {
    let zod = zod_with(CONSTRAINTS, json!({}));
    assert!(!zod.contains("z.coerce"), "{zod}");
}

#[test]
fn coercion_true_coerces_strings_and_numbers_and_keeps_their_checks() {
    let zod = zod_with(CONSTRAINTS, json!({ "coercion": true }));
    assert!(zod.contains("  name: z.coerce.string().min(2),"), "{zod}");
    assert!(
        zod.contains("  age: z.coerce.number().int().min(0),"),
        "{zod}"
    );
    assert!(
        zod.contains("  ratio: z.coerce.number().optional()"),
        "{zod}"
    );
    assert!(zod.contains("  id: z.uuid(),"), "{zod}");
}

#[test]
fn coercion_numbers_coerces_only_numbers() {
    let zod = zod_with(CONSTRAINTS, json!({ "coercion": { "numbers": true } }));
    assert!(
        zod.contains("  age: z.coerce.number().int().min(0),"),
        "{zod}"
    );
    assert!(zod.contains("  name: z.string().min(2),"), "{zod}");
}

#[test]
fn coercion_strings_coerces_only_strings() {
    let zod = zod_with(CONSTRAINTS, json!({ "coercion": { "strings": true } }));
    assert!(zod.contains("  name: z.coerce.string().min(2),"), "{zod}");
    assert!(zod.contains("  age: z.int().min(0),"), "{zod}");
}

#[test]
fn coercion_dates_leaves_iso_date_strings_as_kubb_does_for_string_dates() {
    let zod = zod_with(CONSTRAINTS, json!({ "coercion": { "dates": true } }));
    assert!(
        zod.contains("  at: z.iso.datetime({ offset: true })\n"),
        "{zod}"
    );
    assert!(!zod.contains("z.coerce"), "{zod}");
}

#[test]
fn an_unknown_coercion_key_is_rejected() {
    let result = ZodOptions::from_config(&config(
        json!({ "plugins": { "zod": { "coercion": { "booleans": true } } } }),
    ));
    assert!(result.is_err());
}

const UNIONS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Card:
      type: object
      required: [kind]
      properties:
        kind: { type: string, enum: [card] }
    Wallet:
      type: object
      required: [kind]
      properties:
        kind: { type: string, const: wallet }
    Payment:
      oneOf:
        - $ref: "#/components/schemas/Card"
        - $ref: "#/components/schemas/Wallet"
      discriminator: { propertyName: kind }
    CardOrText:
      oneOf:
        - $ref: "#/components/schemas/Card"
        - type: string
      discriminator: { propertyName: kind }
    Contact:
      oneOf:
        - type: object
          properties: { email: { type: string } }
        - $ref: "#/components/schemas/Card"
    Either:
      anyOf:
        - $ref: "#/components/schemas/Card"
        - type: string
    Tree:
      type: object
      required: [kind]
      properties:
        kind: { type: string, enum: [tree] }
        children: { type: array, items: { $ref: "#/components/schemas/Node" } }
    Leaf:
      type: object
      required: [kind]
      properties:
        kind: { type: string, enum: [leaf] }
    Node:
      oneOf:
        - $ref: "#/components/schemas/Tree"
        - $ref: "#/components/schemas/Leaf"
      discriminator: { propertyName: kind }
"##;

#[test]
fn a_one_of_with_a_discriminator_is_a_discriminated_union() {
    let zod = zod_with(UNIONS, json!({}));
    assert!(
        zod.contains("export const paymentSchema = z.discriminatedUnion('kind', [z.lazy(() => cardSchema), z.lazy(() => walletSchema)]);"),
        "{zod}"
    );
}

#[test]
fn a_discriminated_one_of_with_a_non_object_arm_falls_back_to_a_union() {
    let zod = zod_with(UNIONS, json!({}));
    assert!(
        zod.contains(
            "export const cardOrTextSchema = z.union([z.lazy(() => cardSchema.strict()), z.string()]);"
        ),
        "{zod}"
    );
}

#[test]
fn a_discriminated_one_of_with_a_recursive_arm_falls_back_to_a_union() {
    let zod = zod_with(UNIONS, json!({}));
    assert!(
        zod.contains("export const nodeSchema = z.union([z.lazy(() => treeSchema), z.lazy(() => leafSchema.strict())]);"),
        "{zod}"
    );
    assert!(
        zod.contains("  get children() { return z.array(z.union([treeSchema, leafSchema.strict()])).optional(); }\n"),
        "{zod}"
    );
}

#[test]
fn one_of_type_union_makes_object_members_strict() {
    let zod = zod_with(UNIONS, json!({}));
    assert!(
        zod.contains("export const contactSchema = z.union([z.strictObject({\n  email: z.string().optional()\n}), z.lazy(() => cardSchema.strict())]);"),
        "{zod}"
    );
}

#[test]
fn one_of_type_xor_writes_z_xor_with_members_as_declared() {
    let zod = zod_with(UNIONS, json!({ "oneOfType": "xor" }));
    assert!(
        zod.contains("export const contactSchema = z.xor([z.object({\n  email: z.string().optional()\n}), z.lazy(() => cardSchema)]);"),
        "{zod}"
    );
    assert!(zod.contains("z.discriminatedUnion('kind'"), "{zod}");
}

#[test]
fn any_of_stays_a_plain_union_whatever_the_one_of_type() {
    let zod = zod_with(UNIONS, json!({ "oneOfType": "xor" }));
    assert!(
        zod.contains(
            "export const eitherSchema = z.union([z.lazy(() => cardSchema), z.string()]);"
        ),
        "{zod}"
    );
}

const LINE_BREAKS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Lines: { type: string, pattern: "^a\nb\rc d e$" }
    Escaped: { type: string, pattern: "^a\\\nb$" }
"##;

#[test]
fn line_breaks_in_a_pattern_are_escaped_in_the_regex_literal() {
    let zod = zod_with(LINE_BREAKS, json!({}));
    assert!(
        zod.contains("export const linesSchema = z.string().regex(/^a\\nb\\rc\\u2028d\\u2029e$/);"),
        "{zod}"
    );
    assert!(
        zod.contains("export const escapedSchema = z.string().regex(/^a\\nb$/);"),
        "{zod}"
    );
}

#[test]
fn line_breaks_in_a_pattern_are_escaped_in_the_regexp_string() {
    let zod = zod_with(LINE_BREAKS, json!({ "regexType": "constructor" }));
    assert!(
        zod.contains(
            "export const linesSchema = z.string().regex(new RegExp('^a\\nb\\rc\\u2028d\\u2029e$'));"
        ),
        "{zod}"
    );
    assert!(
        zod.contains("export const escapedSchema = z.string().regex(new RegExp('^a\\\\\\nb$'));"),
        "{zod}"
    );
}

#[test]
fn exclusive_bounds_on_an_integer_are_written_as_gt_and_lt() {
    let zod = zod_with(
        r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Count: { type: integer, minimum: 0, exclusiveMinimum: true, maximum: 10, exclusiveMaximum: true }
"##,
        json!({}),
    );
    assert!(
        zod.contains("export const countSchema = z.int().gt(0).lt(10);"),
        "{zod}"
    );
}

#[test]
fn a_discriminated_one_of_with_a_nullable_object_arm_falls_back_to_a_union() {
    let zod = zod_with(
        r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Card:
      type: object
      required: [kind]
      properties:
        kind: { type: string, enum: [card] }
    Cash:
      type: object
      nullable: true
      required: [kind]
      properties:
        kind: { type: string, enum: [cash] }
    Payment:
      oneOf:
        - $ref: "#/components/schemas/Card"
        - $ref: "#/components/schemas/Cash"
      discriminator: { propertyName: kind }
"##,
        json!({}),
    );
    assert!(
        zod.contains("export const paymentSchema = z.union([z.lazy(() => cardSchema.strict()), z.lazy(() => cashSchema)]);"),
        "{zod}"
    );
}

#[test]
fn coercion_strings_keeps_the_uuid_email_and_url_validators_as_kubb_does() {
    let zod = zod_with(EVERY_FORMAT, json!({ "coercion": { "strings": true } }));
    for field in [
        "id: z.uuid(),",
        "contact: z.email(),",
        "site: z.url(),",
        "at: z.coerce.string(),",
    ] {
        assert!(
            zod.contains(&format!("  {field}")),
            "missing {field}:\n{zod}"
        );
    }
}

#[test]
fn property_names_that_are_not_identifiers_are_quoted() {
    let zod = one_file_with_defaults(&ZodPlugin, AWKWARD_NAMES);
    assert!(zod.contains("  class: z.string(),"), "{zod}");
    assert!(zod.contains("  'x-total': z.int().optional(),"), "{zod}");
    assert!(zod.contains("  $ref: z.string().optional(),"), "{zod}");
    assert!(zod.contains("  ñandú: z.string().optional(),"), "{zod}");
    assert!(zod.contains("  'it\\'s': z.string().optional()"), "{zod}");
}

#[test]
fn a_member_whose_tag_is_a_plain_string_is_extended_with_its_literal() {
    let zod = zod_with(DISCRIMINATORS, json!({}));
    for line in [
        "export const paymentSchema = z.discriminatedUnion('method', [z.lazy(() => cardPaymentSchema.extend({ method: z.literal('card') })), z.lazy(() => walletPaymentSchema.extend({ method: z.literal('wallet') }))]);",
        "export const petSchema = z.discriminatedUnion('pet-type', [z.lazy(() => dogSchema.extend({ 'pet-type': z.literal('Dog') })), z.lazy(() => catSchema.extend({ 'pet-type': z.literal('Cat') }))]);",
        "export const shapeSchema = z.discriminatedUnion('shape', [z.lazy(() => circleSchema), z.lazy(() => squareSchema), z.lazy(() => triangleSchema.extend({ shape: z.literal('tri') }))]);",
        "export const eventSchema = z.intersection(z.discriminatedUnion('type', [",
    ] {
        assert!(zod.contains(line), "missing {line:?} in:\n{zod}");
    }
}

#[test]
fn a_union_with_a_conflicting_or_non_object_member_falls_back_and_still_tags_the_others() {
    let zod = zod_with(DISCRIMINATORS, json!({}));
    assert!(
        zod.contains("export const noteSchema = z.union([z.lazy(() => memoSchema.strict()), z.lazy(() => labelSchema.extend({ kind: z.literal('label') }).strict()), z.string()]);"),
        "{zod}"
    );
}

#[test]
fn a_child_of_a_discriminated_base_intersects_its_tag() {
    let zod = zod_with(DISCRIMINATORS, json!({}));
    assert!(zod.contains("kind: z.literal('Bike')"), "{zod}");
}

#[test]
fn propagate_lets_each_member_carry_its_own_literal() {
    let zod = one_file(
        &ZodPlugin,
        &propagated_spec(DISCRIMINATORS),
        &config(json!({})),
    );
    assert!(
        zod.contains("export const paymentSchema = z.discriminatedUnion('method', [z.lazy(() => cardPaymentSchema), z.lazy(() => walletPaymentSchema)]);"),
        "{zod}"
    );
    assert!(zod.contains("  method: z.literal('card'),\n"), "{zod}");
}
