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
        zod.contains("export const paymentSchema = z.union([z.lazy(() => cardSchema.strict()), z.lazy(() => z.strictObject({ ...cashSchema.def.innerType.shape })).nullable()]);"),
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

const ALL_OF_UNIONS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    VBase:
      type: object
      required: [id]
      properties:
        id: { type: string }
    Extra:
      type: object
      required: [note]
      properties:
        note: { type: string }
    Car:
      type: object
      required: [wheels]
      properties:
        wheels: { type: integer }
    Bike:
      type: object
      required: [pedals]
      properties:
        pedals: { type: boolean }
    Boat:
      type: object
      required: [sails]
      properties:
        sails: { type: integer }
    Ride:
      oneOf:
        - $ref: "#/components/schemas/Car"
        - $ref: "#/components/schemas/Bike"
    Vehicle:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - oneOf:
            - $ref: "#/components/schemas/Car"
            - $ref: "#/components/schemas/Bike"
    InlineVehicle:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - oneOf:
            - type: object
              required: [wheels]
              properties:
                wheels: { type: integer }
            - $ref: "#/components/schemas/Bike"
    RefVehicle:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - $ref: "#/components/schemas/Ride"
    NestedVehicle:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - allOf:
            - $ref: "#/components/schemas/Extra"
            - oneOf:
                - $ref: "#/components/schemas/Car"
                - oneOf:
                    - $ref: "#/components/schemas/Bike"
                    - $ref: "#/components/schemas/Boat"
    TaggedVehicle:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - oneOf:
            - $ref: "#/components/schemas/Car"
            - $ref: "#/components/schemas/Bike"
            - type: object
              required: [sails]
              properties:
                sails: { type: integer }
          discriminator: { propertyName: kind }
    Clash:
      allOf:
        - oneOf:
            - $ref: "#/components/schemas/Car"
            - $ref: "#/components/schemas/Bike"
        - anyOf:
            - $ref: "#/components/schemas/VBase"
            - $ref: "#/components/schemas/Extra"
"##;

fn zod_warnings(yaml: &str, options: serde_json::Value) -> Vec<String> {
    let parsed = spec(yaml);
    let cfg = config(json!({ "plugins": { "zod": options } }));
    let naming = specmint::naming::Naming::new(cfg.naming.clone()).unwrap();
    let ctx = specmint::plugin::PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &parsed,
    };
    specmint::plugin::Plugin::warnings(&ZodPlugin, &ctx, &["zod"]).unwrap()
}

#[test]
fn a_one_of_in_an_all_of_merges_the_other_parts_into_each_strict_member_instead_of_intersecting_them()
 {
    let zod = zod_with(ALL_OF_UNIONS, json!({}));
    assert!(
        zod.contains("export const vehicleSchema = z.union([z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...carSchema.shape })), z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...bikeSchema.shape }))]);"),
        "{zod}"
    );
}

#[test]
fn an_inline_one_of_member_in_an_all_of_spreads_the_other_parts_first() {
    let zod = zod_with(ALL_OF_UNIONS, json!({}));
    assert!(
        zod.contains("export const inlineVehicleSchema = z.union([z.lazy(() => z.strictObject({\n  ...vBaseSchema.shape,\n  wheels: z.int()\n})), z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...bikeSchema.shape }))]);"),
        "{zod}"
    );
}

#[test]
fn a_ref_to_a_one_of_in_an_all_of_is_written_in_place_with_the_other_parts_merged() {
    let zod = zod_with(ALL_OF_UNIONS, json!({}));
    assert!(
        zod.contains("export const refVehicleSchema = z.union([z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...carSchema.shape })), z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...bikeSchema.shape }))]);"),
        "{zod}"
    );
    assert!(
        zod.contains("export const rideSchema = z.union([z.lazy(() => carSchema.strict()), z.lazy(() => bikeSchema.strict())]);"),
        "{zod}"
    );
}

#[test]
fn a_union_nested_in_an_all_of_merges_every_outer_part() {
    let zod = zod_with(ALL_OF_UNIONS, json!({}));
    assert!(
        zod.contains("z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...extraSchema.shape, ...carSchema.shape }))"),
        "{zod}"
    );
    assert!(
        zod.contains("z.union([z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...extraSchema.shape, ...bikeSchema.shape })), z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...extraSchema.shape, ...boatSchema.shape }))])"),
        "{zod}"
    );
}

#[test]
fn a_tagged_strict_member_in_an_all_of_merges_the_other_parts_before_its_tag() {
    let zod = zod_with(ALL_OF_UNIONS, json!({}));
    assert!(
        zod.contains("z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...carSchema.shape, kind: z.literal('Car') }))"),
        "{zod}"
    );
}

#[test]
fn zod_mini_merges_the_other_parts_the_same_way() {
    let zod = zod_with(ALL_OF_UNIONS, json!({ "importPath": "zod/mini" }));
    assert!(
        zod.contains("z.union([z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...carSchema.shape })), z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...bikeSchema.shape }))])"),
        "{zod}"
    );
    assert!(
        zod.contains("z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...carSchema.shape, kind: z.literal('Car') }))"),
        "{zod}"
    );
}

#[test]
fn zod_mini_writes_a_strict_member_outside_an_all_of_with_strict_object() {
    let zod = zod_with(ALL_OF_UNIONS, json!({ "importPath": "zod/mini" }));
    assert!(
        zod.contains("export const rideSchema = z.union([z.lazy(() => z.strictObject({ ...carSchema.shape })), z.lazy(() => z.strictObject({ ...bikeSchema.shape }))]);"),
        "{zod}"
    );
    assert!(!zod.contains(".strict()"), "{zod}");
}

#[test]
fn a_one_of_whose_all_of_parts_cannot_be_merged_keeps_open_members_and_is_reported() {
    let zod = zod_with(ALL_OF_UNIONS, json!({}));
    assert!(
        zod.contains("export const clashSchema = z.intersection(z.union([z.lazy(() => carSchema), z.lazy(() => bikeSchema)]), z.union([z.lazy(() => vBaseSchema), z.lazy(() => extraSchema)]));"),
        "{zod}"
    );
    assert_eq!(
        zod_warnings(ALL_OF_UNIONS, json!({})),
        vec![
            "Clash has a oneOf in an allOf whose other parts are not plain objects, so zod.ts writes its members open: it accepts a value that matches more than one of them".to_string()
        ]
    );
}

#[test]
fn a_one_of_in_an_all_of_is_not_reported_under_xor() {
    assert!(zod_warnings(ALL_OF_UNIONS, json!({ "oneOfType": "xor" })).is_empty());
}

#[test]
fn a_recursive_one_of_in_an_all_of_is_reported() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    VBase:
      type: object
      required: [id]
      properties:
        id: { type: string }
    Leaf:
      type: object
      required: [name]
      properties:
        name: { type: string }
    Branch:
      type: object
      properties:
        children: { type: array, items: { $ref: "#/components/schemas/Tree" } }
    Tree:
      oneOf:
        - $ref: "#/components/schemas/Leaf"
        - $ref: "#/components/schemas/Branch"
    Grove:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - $ref: "#/components/schemas/Tree"
"##;
    assert_eq!(
        zod_warnings(yaml, json!({})),
        vec![
            "Tree has a oneOf whose member Branch is recursive, so zod.ts writes that member open: it accepts keys no member declares and a value that matches more than one member".to_string(),
            "Grove has Tree in an allOf, a recursive oneOf that zod.ts cannot merge the other allOf parts into, so its strict members can reject a valid value with their keys".to_string()
        ]
    );
}

const MINI_PROPERTIES: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Item:
      type: object
      required: [code]
      properties:
        code: { type: string, minLength: 2, maxLength: 4, pattern: "^[A-Z]+$" }
        count: { type: integer, minimum: 1, maximum: 10, nullable: true }
        ratio: { type: number, minimum: 0, exclusiveMinimum: true }
        tags: { type: array, maxItems: 2, items: { type: string } }
        extra: { type: object, additionalProperties: { type: integer } }
"##;

#[test]
fn zod_mini_writes_optional_nullable_and_checks_in_their_functional_form() {
    let zod = zod_with(MINI_PROPERTIES, json!({ "importPath": "zod/mini" }));
    assert!(
        zod.contains(
            "  code: z.string().check(z.minLength(2), z.maxLength(4), z.regex(/^[A-Z]+$/)),"
        ),
        "{zod}"
    );
    assert!(
        zod.contains("  count: z.optional(z.nullable(z.int().check(z.gte(1), z.lte(10)))),"),
        "{zod}"
    );
    assert!(
        zod.contains("  ratio: z.optional(z.number().check(z.gt(0))),"),
        "{zod}"
    );
    assert!(
        zod.contains("  tags: z.optional(z.array(z.string()).check(z.maxLength(2))),"),
        "{zod}"
    );
    assert!(
        zod.contains("  extra: z.optional(z.catchall(z.object({\n\n}), z.int()))"),
        "{zod}"
    );
    for chained in [
        ").optional(",
        ").nullable(",
        ").min(",
        ").max(",
        ").gt(",
        ").regex(",
        ").catchall(",
        ").strict(",
    ] {
        assert!(!zod.contains(chained), "{chained}: {zod}");
    }
}

#[test]
fn zod_mini_coerces_integers_with_an_int_check() {
    let zod = zod_with(
        MINI_PROPERTIES,
        json!({ "importPath": "zod/mini", "coercion": true }),
    );
    assert!(
        zod.contains("z.coerce.number().check(z.int(), z.gte(1), z.lte(10))"),
        "{zod}"
    );
}

#[test]
fn zod_keeps_chained_checks() {
    let zod = zod_with(MINI_PROPERTIES, json!({}));
    assert!(
        zod.contains("  count: z.int().min(1).max(10).nullable().optional(),"),
        "{zod}"
    );
}

const ENUM_CYCLE: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Color: { type: string, enum: [red, green] }
    Maybe: { type: string, enum: [a, b], nullable: true }
    Bag:
      type: array
      items:
        oneOf:
          - { $ref: "#/components/schemas/Bag" }
          - { $ref: "#/components/schemas/Color" }
          - { $ref: "#/components/schemas/Maybe" }
    Forest:
      type: array
      items: { $ref: "#/components/schemas/Forest" }
"##;

fn zod_and_types(yaml: &str, ts: serde_json::Value) -> (String, String) {
    let files = files(
        &[&TsPlugin, &ZodPlugin],
        &spec(yaml),
        &config(json!({ "plugins": { "ts": ts, "zod": true } })),
    );
    (files["zod.ts"].clone(), files["types.ts"].clone())
}

#[test]
fn a_cycle_through_a_typescript_enum_writes_its_own_type_with_the_enum_values() {
    let (zod, _) = zod_and_types(ENUM_CYCLE, json!({ "enum": { "type": "enum" } }));
    assert!(
        zod.contains("import type { Forest } from './types';\n"),
        "{zod}"
    );
    assert!(
        zod.contains(
            "type Bag = (Bag | z.infer<typeof colorSchema> | z.infer<typeof maybeSchema>)[];"
        ),
        "{zod}"
    );
    assert!(
        zod.contains("export const bagSchema: z.ZodType<Bag> = "),
        "{zod}"
    );
}

#[test]
fn a_nullable_as_const_enum_in_a_cycles_union_keeps_its_null() {
    let (zod, types) = zod_and_types(ENUM_CYCLE, json!({}));
    assert!(
        types.contains("export type Bag = (Bag | ColorKey | MaybeKey | null)[];"),
        "{types}"
    );
    assert!(
        zod.contains("import type { Bag, Forest } from './types';\n"),
        "{zod}"
    );
}

const OPEN_MEMBERS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    VBase: { type: object, required: [id], properties: { id: { type: string } } }
    Extra: { type: object, required: [note], properties: { note: { type: string } } }
    Car: { type: object, required: [wheels], properties: { wheels: { type: integer } } }
    Bike: { type: object, required: [pedals], properties: { pedals: { type: boolean } } }
    NullableBike: { type: object, nullable: true, required: [pedals], properties: { pedals: { type: boolean } } }
    NullableBase: { type: object, nullable: true, required: [id], properties: { id: { type: string } } }
    NullableVehicle: { allOf: [{ $ref: "#/components/schemas/VBase" }, { oneOf: [{ $ref: "#/components/schemas/Car" }, { $ref: "#/components/schemas/NullableBike" }] }] }
    ComposedVehicle: { allOf: [{ $ref: "#/components/schemas/VBase" }, { oneOf: [{ $ref: "#/components/schemas/Car" }, { allOf: [{ $ref: "#/components/schemas/Bike" }, { $ref: "#/components/schemas/Extra" }] }] }] }
    NullableBaseVehicle: { allOf: [{ $ref: "#/components/schemas/NullableBase" }, { oneOf: [{ $ref: "#/components/schemas/Car" }, { $ref: "#/components/schemas/Bike" }] }] }
    Twig: { type: object, properties: { twigs: { type: array, items: { $ref: "#/components/schemas/Twig" } } } }
    TwigVehicle: { allOf: [{ $ref: "#/components/schemas/VBase" }, { oneOf: [{ $ref: "#/components/schemas/Car" }, { $ref: "#/components/schemas/Twig" }] }] }
"##;

#[test]
fn a_nullable_member_of_a_one_of_in_an_all_of_is_merged_and_loses_its_null() {
    let zod = zod_with(OPEN_MEMBERS, json!({}));
    assert!(
        zod.contains("export const nullableVehicleSchema = z.union([z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...carSchema.shape })), z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...nullableBikeSchema.def.innerType.shape }))]);"),
        "{zod}"
    );
}

#[test]
fn an_all_of_member_of_a_one_of_is_merged_into_one_strict_object() {
    let zod = zod_with(OPEN_MEMBERS, json!({}));
    assert!(
        zod.contains("export const composedVehicleSchema = z.union([z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...carSchema.shape })), z.lazy(() => z.strictObject({ ...vBaseSchema.shape, ...bikeSchema.shape, ...extraSchema.shape }))]);"),
        "{zod}"
    );
}

#[test]
fn a_nullable_all_of_part_is_merged_into_the_strict_members() {
    let zod = zod_with(OPEN_MEMBERS, json!({}));
    assert!(
        zod.contains("export const nullableBaseVehicleSchema = z.union([z.lazy(() => z.strictObject({ ...nullableBaseSchema.def.innerType.shape, ...carSchema.shape })), z.lazy(() => z.strictObject({ ...nullableBaseSchema.def.innerType.shape, ...bikeSchema.shape }))]);"),
        "{zod}"
    );
}

#[test]
fn a_recursive_member_left_open_is_reported_by_name() {
    assert_eq!(
        zod_warnings(OPEN_MEMBERS, json!({})),
        vec![
            "TwigVehicle has a oneOf whose member Twig is recursive, so zod.ts writes that member open: it accepts keys no member declares and a value that matches more than one member".to_string()
        ]
    );
}

#[test]
fn a_one_of_whose_members_are_all_left_open_is_reported() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Twig: { type: object, properties: { twigs: { type: array, items: { $ref: "#/components/schemas/Twig" } } } }
    Root: { type: object, properties: { roots: { type: array, items: { $ref: "#/components/schemas/Root" } } } }
    Plant: { oneOf: [{ $ref: "#/components/schemas/Twig" }, { $ref: "#/components/schemas/Root" }] }
"##;
    assert_eq!(
        zod_warnings(yaml, json!({})),
        ["Twig", "Root"].map(|member| format!(
            "Plant has a oneOf whose member {member} is recursive, so zod.ts writes that member open: it accepts keys no member declares and a value that matches more than one member"
        ))
    );
}

#[test]
fn a_spec_without_component_schemas_writes_an_empty_file() {
    let zod = one_file(
        &ZodPlugin,
        &spec("openapi: 3.0.3\ninfo: { title: t, version: '1' }\npaths: {}\n"),
        &config(json!({ "plugins": { "zod": true } })),
    );
    assert_eq!(zod, "");
}

#[test]
fn a_proto_property_that_zod_drops_is_reported() {
    let spec = spec(
        r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Holder:
      type: object
      properties:
        nested: { type: array, items: { type: object, properties: { __proto__: { type: string } } } }
    Plain: { type: string, enum: [__proto__] }
    Alias: { $ref: "#/components/schemas/Holder" }
"##,
    );
    let cfg = config(json!({ "plugins": { "ts": true, "zod": true } }));
    let naming = specmint::naming::Naming::new(cfg.naming.clone()).unwrap();
    let context = specmint::plugin::PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &spec,
    };
    assert_eq!(
        specmint::plugin::Plugin::warnings(&ZodPlugin, &context, &["ts", "zod"]).unwrap(),
        [
            "Holder has a property named `__proto__`, which zod drops, so zod.ts neither checks it nor returns it from parse"
        ]
    );
}

#[test]
fn a_type_list_checks_each_type_with_its_own_keywords() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Nulls: { type: array, items: { type: ["null"] } }
    Several: { type: [string, integer, "null"], minLength: 2, minimum: 5 }
    Mixed:
      type: [object, array]
      properties: { name: { type: string } }
      items: { type: string }
      maxItems: 3
"##;
    for (import_path, expected) in [
        (
            "zod",
            [
                "z.array(z.null())",
                "z.union([z.string().min(2), z.int().min(5)]).nullable()",
                "z.array(z.string()).max(3)",
            ],
        ),
        (
            "zod/mini",
            [
                "z.array(z.null())",
                "z.nullable(z.union([z.string().check(z.minLength(2)), z.int().check(z.gte(5))]))",
                "z.array(z.string()).check(z.maxLength(3))",
            ],
        ),
    ] {
        let options = json!({ "plugins": { "zod": { "importPath": import_path } } });
        let zod = one_file(&ZodPlugin, &spec(yaml), &config(options));
        for expected in expected {
            assert!(zod.contains(expected), "missing {expected:?}:\n{zod}");
        }
    }
}

#[test]
fn a_recursive_union_reached_through_an_alias_is_written_once() {
    let out = one_file_with_defaults(
        &ZodPlugin,
        r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Node: { anyOf: [ { type: object, properties: { p: { oneOf: [ { type: object, properties: { next: { $ref: "#/components/schemas/Alias" } } } ] } } } ] }
    Alias: { allOf: [ { $ref: "#/components/schemas/Node" } ] }
"##,
    );
    assert!(
        out.contains("get next() { return aliasSchema.optional(); }"),
        "{out}"
    );
    assert!(
        out.contains("export const aliasSchema = z.lazy(() => nodeSchema);"),
        "{out}"
    );
    assert_eq!(out.matches("get p()").count(), 2, "{out}");
}

const MAP_CYCLES: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Map: { type: object, additionalProperties: { $ref: "#/components/schemas/Map" } }
    Settings:
      type: object
      properties: { name: { type: string } }
      additionalProperties: { $ref: "#/components/schemas/Settings" }
    Value:
      oneOf:
        - { type: string }
        - { type: array, items: { $ref: "#/components/schemas/Value" } }
        - { $ref: "#/components/schemas/Values" }
    Values: { type: object, additionalProperties: { $ref: "#/components/schemas/Value" } }
    Tree: { type: object, properties: { woods: { $ref: "#/components/schemas/Woods" } } }
    Woods: { type: object, additionalProperties: { $ref: "#/components/schemas/Tree" } }
"##;

#[test]
fn a_cycle_through_map_values_alone_is_annotated_with_its_type() {
    let zod = one_file(
        &ZodPlugin,
        &spec(MAP_CYCLES),
        &config(json!({ "plugins": { "ts": true, "zod": true } })),
    );
    for line in [
        "import type { Map, Settings, Value } from './types';",
        "export const mapSchema: z.ZodType<Map> = z.object({",
        "export const settingsSchema: z.ZodType<Settings> = z.object({",
        "export const valueSchema: z.ZodType<Value> = z.union([",
        "export const valuesSchema = z.object({",
        "export const treeSchema = z.object({",
        "export const woodsSchema = z.object({",
    ] {
        assert!(zod.contains(line), "{line}\n{zod}");
    }
}

#[test]
fn types_zod_writes_itself_cover_the_maps_on_the_cycle() {
    let zod = one_file(
        &ZodPlugin,
        &spec(MAP_CYCLES),
        &config(json!({ "plugins": { "zod": true } })),
    );
    for line in [
        "type Map = { [key: string]: Map };",
        "type Value = string | Value[] | Values;",
        "type Values = { [key: string]: Value };",
        "export const valuesSchema: z.ZodType<Values> = z.object({",
        "export const woodsSchema = z.object({",
    ] {
        assert!(zod.contains(line), "{line}\n{zod}");
    }
}
