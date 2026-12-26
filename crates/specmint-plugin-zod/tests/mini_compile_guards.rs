use serde_json::json;
use specmint::testing::{TINY, config, one_file, spec};
use specmint_plugin_zod::{ZodOptions, ZodPlugin};

fn zod_with(yaml: &str, options: serde_json::Value) -> String {
    one_file(
        &ZodPlugin,
        &spec(yaml),
        &config(json!({ "plugins": { "zod": options } })),
    )
}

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

fn options_error(options: serde_json::Value) -> String {
    ZodOptions::from_config(&config(json!({ "plugins": { "zod": options } })))
        .unwrap_err()
        .to_string()
}

const CYCLE: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Forest:
      type: array
      items: { $ref: "#/components/schemas/Forest" }
    Node:
      type: object
      properties:
        children: { type: array, items: { $ref: "#/components/schemas/Node" } }
    Holder:
      type: object
      properties:
        node: { $ref: "#/components/schemas/Node" }
    Tag:
      type: object
      required: [label]
      properties:
        label: { type: string }
"##;

const ROOTS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /count:
    get:
      operationId: getCount
      parameters:
        - { name: limit, in: query, schema: { type: integer } }
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { type: integer } } }
components:
  schemas:
    Count: { type: integer }
    Name: { type: string }
    Either:
      oneOf:
        - $ref: "#/components/schemas/Count"
        - $ref: "#/components/schemas/Name"
    Shape:
      type: object
      required: [count]
      properties:
        count: { type: integer }
    Alias:
      $ref: "#/components/schemas/Shape"
"##;

const GUARD_CLASH: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Pet:
      type: object
      properties:
        name: { type: string }
    IsPet:
      type: object
      properties:
        flag: { type: boolean }
"##;

#[test]
fn mini_true_writes_the_functional_forms_and_imports_zod_mini() {
    let zod = zod_with(TINY, json!({ "mini": true }));
    assert!(zod.starts_with("import * as z from 'zod/mini';\n"), "{zod}");
    assert!(
        zod.contains("tag: z.optional(z.nullable(z.string()))"),
        "{zod}"
    );
    assert!(!zod.contains(".optional()"), "{zod}");
}

#[test]
fn mini_true_with_an_import_path_of_your_own_imports_z_by_name_and_writes_the_functional_forms() {
    let zod = zod_with(
        TINY,
        json!({ "mini": true, "importPath": "@acme/zod-mini" }),
    );
    assert!(
        zod.starts_with("import { z } from '@acme/zod-mini';\n"),
        "{zod}"
    );
    assert!(zod.contains("z.optional("), "{zod}");
}

#[test]
fn mini_true_annotates_a_cycle_with_no_object_on_it_as_a_zod_mini_type() {
    let zod = zod_with(CYCLE, json!({ "mini": true }));
    assert!(
        zod.contains(
            "export const forestSchema: z.ZodMiniType<Forest> = z.array(z.lazy(() => forestSchema));"
        ),
        "{zod}"
    );
}

#[test]
fn import_path_zod_mini_still_switches_to_the_functional_forms_without_mini() {
    let zod = zod_with(TINY, json!({ "importPath": "zod/mini" }));
    assert!(zod.contains("z.optional("), "{zod}");
}

#[test]
fn mini_true_with_import_path_zod_is_a_config_error_naming_the_fix() {
    let message = options_error(json!({ "mini": true, "importPath": "zod" }));
    assert!(
        message.contains(
            "plugins.zod: `mini: true` writes the functional forms of zod/mini, such as z.catchall and z.extend, which `zod` does not export; import from `zod/mini`, or set mini to false"
        ),
        "{message}"
    );
}

#[test]
fn compile_is_off_by_default() {
    let zod = zod_with(TINY, json!({}));
    assert!(!zod.contains("z.compile"), "{zod}");
}

#[test]
fn compile_wraps_each_schema_and_operation_schema_in_z_compile() {
    let zod = zod_with(TINY, json!({ "compile": true }));
    assert!(
        zod.contains(
            "export const errorSchema = z.compile(z.object({\n  message: z.string()\n}));"
        ),
        "{zod}"
    );
    assert!(
        zod.contains("export const listPetsQueryLimitSchema = z.compile(z.int().optional());"),
        "{zod}"
    );
    assert!(
        zod.contains("export const listPetsStatus200Schema = z.compile(z.array(petSchema));"),
        "{zod}"
    );
}

#[test]
fn compile_writes_an_alias_as_the_compiled_schema_it_names() {
    let zod = zod_with(TINY, json!({ "compile": true }));
    assert!(
        zod.contains("export const createPetStatus201Schema = petSchema;"),
        "{zod}"
    );
    let zod = zod_with(ROOTS, json!({ "compile": true }));
    assert!(
        zod.contains("export const aliasSchema = shapeSchema;"),
        "{zod}"
    );
}

const FORWARD: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Owner:
      type: object
      properties:
        pet: { $ref: "#/components/schemas/Pet" }
    Pet:
      type: object
      properties:
        tag: { $ref: "#/components/schemas/Tag" }
    Tag: { type: string }
"##;

#[test]
fn compile_writes_each_schema_after_the_schemas_it_refers_to() {
    let zod = zod_with(FORWARD, json!({ "compile": true }));
    let at = |name: &str| zod.find(&format!("export const {name} ")).unwrap();
    assert!(at("tagSchema") < at("petSchema"), "{zod}");
    assert!(at("petSchema") < at("ownerSchema"), "{zod}");
    let zod = zod_with(FORWARD, json!({}));
    let at = |name: &str| zod.find(&format!("export const {name} ")).unwrap();
    assert!(at("ownerSchema") < at("petSchema"), "{zod}");
}

#[test]
fn compile_strict_passes_strict_to_z_compile() {
    let zod = zod_with(TINY, json!({ "compile": { "strict": true } }));
    assert!(
        zod.contains("export const errorSchema = z.compile(z.object({\n  message: z.string()\n}), { strict: true });"),
        "{zod}"
    );
}

#[test]
fn compile_with_strict_false_compiles_without_strict() {
    let zod = zod_with(TINY, json!({ "compile": { "strict": false } }));
    assert!(
        zod.contains("export const errorSchema = z.compile(z.object({"),
        "{zod}"
    );
    assert!(!zod.contains("strict: true"), "{zod}");
}

#[test]
fn compile_leaves_recursive_schemas_and_their_users_uncompiled_and_warns() {
    let zod = zod_with(CYCLE, json!({ "compile": true }));
    assert!(
        zod.contains("export const tagSchema = z.compile(z.object({"),
        "{zod}"
    );
    assert!(!zod.contains("forestSchema = z.compile"), "{zod}");
    assert!(!zod.contains("nodeSchema = z.compile"), "{zod}");
    assert!(!zod.contains("holderSchema = z.compile"), "{zod}");
    let warnings = zod_warnings(CYCLE, json!({ "compile": true }));
    assert!(
        warnings.contains(
            &"Forest, Node and Holder are recursive or reach a recursive schema, which z.compile cannot compile, so zod.ts leaves them uncompiled".to_string()
        ),
        "{warnings:?}"
    );
}

#[test]
fn compile_leaves_a_coerced_root_and_a_union_reaching_one_uncompiled_but_compiles_coerced_properties()
 {
    let options = json!({ "compile": { "strict": true }, "coercion": true });
    let zod = zod_with(ROOTS, options.clone());
    assert!(
        zod.contains("export const countSchema = z.coerce.number()"),
        "{zod}"
    );
    assert!(
        zod.contains("export const eitherSchema = z.union(["),
        "{zod}"
    );
    assert!(
        zod.contains("export const shapeSchema = z.compile(z.object({"),
        "{zod}"
    );
    assert!(
        zod.contains("export const getCountQueryLimitSchema = z.compile(z.int().optional(), { strict: true });"),
        "{zod}"
    );
    assert!(
        zod.contains("export const getCountStatus200Schema = z.coerce.number()"),
        "{zod}"
    );
    let warnings = zod_warnings(ROOTS, options);
    assert!(
        warnings.contains(
            &"Count, Name, Either and getCountStatus200Schema coerce their value, which z.compile cannot compile, so zod.ts leaves them uncompiled".to_string()
        ),
        "{warnings:?}"
    );
}

#[test]
fn compile_leaves_an_xor_union_uncompiled_and_warns() {
    let options = json!({ "compile": true, "oneOfType": "xor" });
    let zod = zod_with(ROOTS, options.clone());
    assert!(zod.contains("export const eitherSchema = z.xor(["), "{zod}");
    assert!(
        zod.contains("export const countSchema = z.compile(z.int());"),
        "{zod}"
    );
    assert!(
        zod_warnings(ROOTS, options).contains(
            &"Either is a z.xor union, which z.compile cannot compile, so zod.ts leaves it uncompiled".to_string()
        )
    );
}

#[test]
fn compile_does_not_warn_when_everything_compiles() {
    assert!(zod_warnings(TINY, json!({ "compile": true })).is_empty());
}

#[test]
fn an_unknown_compile_key_is_rejected() {
    assert!(
        ZodOptions::from_config(&config(
            json!({ "plugins": { "zod": { "compile": { "fast": true } } } })
        ))
        .is_err()
    );
}

#[test]
fn type_guards_are_off_by_default() {
    let zod = zod_with(TINY, json!({}));
    assert!(!zod.contains("isPet"), "{zod}");
    assert!(!zod.contains("assertPet"), "{zod}");
}

#[test]
fn type_guards_write_an_is_guard_and_an_assert_function_per_schema() {
    let zod = zod_with(TINY, json!({ "typeGuards": true }));
    assert!(
        zod.contains(
            "export const isPet = (data: unknown): data is z.input<typeof petSchema> => petSchema.validate(data);\n"
        ),
        "{zod}"
    );
    assert!(
        zod.contains(
            "export function assertPet(data: unknown): asserts data is z.input<typeof petSchema> {\n  if (!petSchema.validate(data)) {\n    petSchema.parse(data);\n  }\n}\n"
        ),
        "{zod}"
    );
    assert!(zod.contains("export const isError = "), "{zod}");
    assert!(zod.contains("export const isAccountTypeEnum = "), "{zod}");
}

#[test]
fn type_guards_are_written_for_component_schemas_only() {
    let zod = zod_with(TINY, json!({ "typeGuards": true }));
    assert!(!zod.contains("isListPets"), "{zod}");
    assert!(!zod.contains("assertCreatePet"), "{zod}");
}

#[test]
fn type_guards_in_mini_call_the_functional_validate_and_parse() {
    let zod = zod_with(TINY, json!({ "typeGuards": true, "mini": true }));
    assert!(
        zod.contains(
            "export const isPet = (data: unknown): data is z.input<typeof petSchema> => z.validate(petSchema, data);\n"
        ),
        "{zod}"
    );
    assert!(
        zod.contains("  if (!z.validate(petSchema, data)) {\n    z.parse(petSchema, data);\n  }\n"),
        "{zod}"
    );
}

#[test]
fn type_guards_pick_is_or_assert() {
    let zod = zod_with(TINY, json!({ "typeGuards": { "is": false } }));
    assert!(!zod.contains("isPet"), "{zod}");
    assert!(zod.contains("export function assertPet("), "{zod}");
    let zod = zod_with(TINY, json!({ "typeGuards": { "assert": false } }));
    assert!(zod.contains("export const isPet = "), "{zod}");
    assert!(!zod.contains("assertPet"), "{zod}");
}

#[test]
fn a_type_guard_of_an_annotated_cycle_narrows_to_its_type() {
    let zod = zod_with(CYCLE, json!({ "typeGuards": true }));
    assert!(
        zod.contains(
            "export const isForest = (data: unknown): data is Forest => forestSchema.validate(data);"
        ),
        "{zod}"
    );
    assert!(
        zod.contains("export function assertForest(data: unknown): asserts data is Forest {"),
        "{zod}"
    );
    assert!(
        zod.contains(
            "export const isNode = (data: unknown): data is z.input<typeof nodeSchema> => "
        ),
        "{zod}"
    );
}

#[test]
fn type_guards_follow_inferred_types_and_come_after_them() {
    let zod = zod_with(TINY, json!({ "typeGuards": true, "inferred": true }));
    let schema = zod.find("export type PetSchemaType").unwrap();
    let guard = zod.find("export const isPet").unwrap();
    assert!(schema < guard, "{zod}");
}

#[test]
fn a_type_guard_that_clashes_with_a_schema_name_is_renamed() {
    let zod = zod_with(
        GUARD_CLASH,
        json!({ "typeGuards": true, "naming": { "suffix": "" } }),
    );
    let declared = |name: &str| {
        zod.matches(&format!("export const {name} ")).count()
            + zod.matches(&format!("export const {name}:")).count()
    };
    assert_eq!(declared("isPet"), 1, "{zod}");
}

#[test]
fn compile_and_type_guards_together_guard_the_compiled_schema() {
    let zod = zod_with(TINY, json!({ "typeGuards": true, "compile": true }));
    assert!(zod.contains("export const petSchema = z.compile("), "{zod}");
    assert!(zod.contains("=> petSchema.validate(data);"), "{zod}");
}

const NESTED: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    User:
      type: object
      required: [shape]
      properties:
        shape: { $ref: "#/components/schemas/Alias" }
    Either:
      oneOf:
        - $ref: "#/components/schemas/Alias"
        - type: string
    Tagged:
      oneOf:
        - $ref: "#/components/schemas/Alias"
        - $ref: "#/components/schemas/Other"
      discriminator: { propertyName: kind }
    Alias: { $ref: "#/components/schemas/Shape" }
    Shape:
      type: object
      required: [kind]
      properties:
        kind: { type: string }
    Other:
      type: object
      required: [kind]
      properties:
        kind: { type: string }
"##;

#[test]
fn compile_reads_the_schemas_a_schema_refers_to_without_a_lazy() {
    let zod = zod_with(NESTED, json!({ "compile": true }));
    assert!(zod.contains("shape: aliasSchema\n"), "{zod}");
    assert!(!zod.contains("z.lazy("), "{zod}");
}

#[test]
fn a_union_member_that_is_an_alias_is_made_strict_or_tagged_through_the_object_it_names() {
    let zod = zod_with(NESTED, json!({}));
    assert!(
        zod.contains("z.union([z.lazy(() => shapeSchema.strict()), z.string()])"),
        "{zod}"
    );
    assert!(
        zod.contains("z.lazy(() => shapeSchema.extend({ kind: z.literal('Alias') }))"),
        "{zod}"
    );
    let mini = zod_with(NESTED, json!({ "mini": true }));
    assert!(
        mini.contains("z.lazy(() => z.extend(shapeSchema, { kind: z.literal('Alias') }))"),
        "{mini}"
    );
}

const SHARED_TAG: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    One:
      oneOf:
        - $ref: "#/components/schemas/A"
        - $ref: "#/components/schemas/B"
      discriminator: { propertyName: t }
    A:
      type: object
      required: [t]
      properties:
        t: { type: string, enum: [a, b] }
    B:
      type: object
      required: [t]
      properties:
        t: { type: string, enum: [b, c] }
    NullTag:
      anyOf:
        - type: object
          required: [t]
          properties: { t: { type: string, nullable: true, enum: [a] } }
        - type: object
          required: [t]
          properties: { t: { type: string, nullable: true, enum: [b] } }
      discriminator: { propertyName: t }
"##;

#[test]
fn members_that_share_a_tag_are_a_plain_union_and_a_warning() {
    let zod = zod_with(SHARED_TAG, json!({}));
    assert!(!zod.contains("z.discriminatedUnion"), "{zod}");
    assert!(zod.contains("export const oneSchema = z.union(["), "{zod}");
    assert_eq!(
        zod_warnings(SHARED_TAG, json!({})),
        [
            "One has more than one member whose t can be 'b', which z.discriminatedUnion rejects, so zod.ts writes it as a union without the discriminator",
            "NullTag has more than one member whose t can be null, which z.discriminatedUnion rejects, so zod.ts writes it as a union without the discriminator",
        ]
    );
}

const PROTOTYPE_KEY: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Magic:
      type: object
      properties:
        __proto__: { type: string }
    User:
      type: object
      properties:
        magic: { $ref: "#/components/schemas/Magic" }
"##;

#[test]
fn compile_leaves_an_object_with_a_proto_property_uncompiled_and_compiles_its_users() {
    let options = json!({ "compile": { "strict": true } });
    let zod = zod_with(PROTOTYPE_KEY, options.clone());
    assert!(
        zod.contains("export const magicSchema = z.object("),
        "{zod}"
    );
    assert!(
        zod.contains("export const userSchema = z.compile("),
        "{zod}"
    );
    let warnings = zod_warnings(PROTOTYPE_KEY, options);
    assert!(
        warnings.contains(
            &"Magic has a property named `__proto__`, which z.compile cannot compile, so zod.ts leaves it uncompiled".to_string()
        ),
        "{warnings:?}"
    );
}

#[test]
fn inline_members_that_share_a_tag_are_a_union_without_a_warning_because_they_were_never_discriminated()
 {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Optional:
      oneOf:
        - type: object
          properties: { t: { type: string, enum: [a, b] } }
        - type: object
          properties: { t: { type: string, enum: [b, c] } }
      discriminator: { propertyName: t }
"##;
    let zod = zod_with(yaml, json!({}));
    assert!(zod.contains("optionalSchema = z.union(["), "{zod}");
    assert_eq!(zod_warnings(yaml, json!({})), Vec::<String>::new());
}
