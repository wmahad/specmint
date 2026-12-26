use specmint::config::Config;
use specmint_plugin_faker::FakerOptions;
use specmint_plugin_msw::MswOptions;
use specmint_plugin_ts::{EnumStyle, ObjectSyntax, TsOptions};
use specmint_plugin_zod::ZodOptions;

fn config(plugins_json: &str) -> Config {
    let plugins: serde_json::Value = serde_json::from_str(plugins_json).unwrap();
    Config::for_plugins(serde_json::json!({ "plugins": plugins })).unwrap()
}

#[test]
fn default_plugin_names_are_unchanged() {
    assert_eq!(
        FakerOptions::default().names().unwrap().name("Pet"),
        "createPet"
    );
    assert_eq!(
        MswOptions::default()
            .handler_names()
            .unwrap()
            .name("list_pets"),
        "listPetsHandler"
    );
    assert_eq!(
        ZodOptions::default().schema_name("PetStatus"),
        "petStatusSchema"
    );
}

#[test]
fn the_factories_plugin_reads_its_naming_rule_and_overrides() {
    let cfg = config(
        r#"{ "faker": {
            "naming": { "prefix": "make", "suffix": "Fake" },
            "overrides": [
                { "match": { "kind": "schemaName", "pattern": "^Pet$" }, "naming": { "prefix": "build" } }
            ]
        } }"#,
    );
    let names = FakerOptions::from_config(&cfg).unwrap().names().unwrap();

    assert_eq!(names.name("Pet"), "buildPetFake");
    assert_eq!(names.name("Error"), "makeErrorFake");
}

#[test]
fn the_msw_plugin_reads_its_naming_rule_and_overrides() {
    let cfg = config(
        r#"{ "msw": {
            "naming": { "case": "PascalCase", "suffix": "Msw" },
            "overrides": [
                { "match": { "kind": "operationId", "pattern": "^getPet$" }, "naming": { "prefix": "msw", "suffix": "" } }
            ]
        } }"#,
    );
    let names = MswOptions::from_config(&cfg)
        .unwrap()
        .handler_names()
        .unwrap();

    assert_eq!(names.name("listPets"), "ListPetsMsw");
    assert_eq!(names.name("getPet"), "mswGetPet");
}

#[test]
fn the_zod_plugin_reads_its_naming_rule() {
    let cfg = config(r#"{ "zod": { "naming": { "case": "PascalCase", "suffix": "Zod" } } }"#);

    assert_eq!(
        ZodOptions::from_config(&cfg)
            .unwrap()
            .schema_name("PetStatus"),
        "PetStatusZod"
    );
}

#[test]
fn the_types_plugin_reads_its_enum_style_and_syntax_overrides() {
    let cfg = config(
        r#"{ "ts": {
            "enum": { "type": "asConst" },
            "overrides": [
                { "match": { "kind": "schemaName", "pattern": "Discriminator$" }, "enum": { "type": "literal" } },
                { "match": { "kind": "schemaName", "pattern": "^Pet$" }, "syntaxType": "interface" }
            ]
        } }"#,
    );
    let styles = TsOptions::from_config(&cfg).unwrap().styles().unwrap();

    assert_eq!(
        styles.enum_style("CardTypeDiscriminator"),
        EnumStyle::Literal
    );
    assert_eq!(styles.enum_style("AccountTypeEnum"), EnumStyle::AsConst);
    assert_eq!(styles.syntax("Pet"), ObjectSyntax::Interface);
    assert_eq!(styles.syntax("Error"), ObjectSyntax::Type);
}

#[test]
fn a_bad_override_pattern_names_the_plugin() {
    let cfg = config(
        r#"{ "faker": { "overrides": [
            { "match": { "kind": "schemaName", "pattern": "(" }, "naming": { "prefix": "x" } }
        ] } }"#,
    );
    let err = FakerOptions::from_config(&cfg)
        .unwrap()
        .names()
        .err()
        .unwrap()
        .to_string();

    assert!(err.contains("plugins.faker.overrides"), "{err}");
}

#[test]
fn a_partial_naming_rule_keeps_the_plugins_other_defaults() {
    let cfg = config(
        r#"{
            "faker": { "naming": { "suffix": "Fake" } },
            "msw": { "naming": { "suffix": "Msw" } },
            "zod": { "naming": { "prefix": "z" } }
        }"#,
    );

    assert_eq!(
        FakerOptions::from_config(&cfg)
            .unwrap()
            .names()
            .unwrap()
            .name("Pet"),
        "createPetFake"
    );
    assert_eq!(
        MswOptions::from_config(&cfg)
            .unwrap()
            .handler_names()
            .unwrap()
            .name("list_pets"),
        "listPetsMsw"
    );
    assert_eq!(
        ZodOptions::from_config(&cfg)
            .unwrap()
            .schema_name("PetStatus"),
        "zpetStatusSchema"
    );
}

#[test]
fn an_override_with_a_kind_the_plugin_never_matches_is_an_error() {
    let factories = config(
        r#"{ "faker": { "overrides": [
            { "match": { "kind": "operationId", "pattern": "^getPet$" }, "naming": { "prefix": "x" } }
        ] } }"#,
    );
    let err = FakerOptions::from_config(&factories)
        .unwrap()
        .names()
        .err()
        .unwrap()
        .to_string();
    assert_eq!(
        err,
        "config: plugins.faker.overrides: `kind: \"operationId\"` never applies here; \
         these overrides match `kind: \"schemaName\"`"
    );

    let msw = config(
        r#"{ "msw": { "overrides": [
            { "match": { "kind": "schemaName", "pattern": "^Pet$" }, "naming": { "prefix": "x" } }
        ] } }"#,
    );
    let err = MswOptions::from_config(&msw)
        .unwrap()
        .handler_names()
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("plugins.msw.overrides: `kind: \"schemaName\"` never applies here"),
        "{err}"
    );

    let types = config(
        r#"{ "ts": { "overrides": [
            { "match": { "kind": "operationId", "pattern": "." }, "enum": { "type": "literal" } }
        ] } }"#,
    );
    let err = TsOptions::from_config(&types)
        .unwrap()
        .styles()
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("plugins.ts.overrides: `kind: \"operationId\"` never applies here"),
        "{err}"
    );
}

const COLLIDING: &str = r##"openapi: 3.0.3
info: { title: collisions, version: "1" }
paths:
  /things:
    get:
      operationId: listThings
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Pet-x" }
components:
  schemas:
    Date:
      type: object
      properties:
        day: { type: string }
    _Date:
      type: object
      properties:
        inner: { $ref: "#/components/schemas/Date" }
    PetX:
      type: object
      properties:
        when: { $ref: "#/components/schemas/Date" }
    Pet-x:
      type: object
      properties:
        other: { $ref: "#/components/schemas/PetX" }
        stamp: { $ref: "#/components/schemas/_Date" }
"##;

#[test]
fn colliding_schema_names_are_suffixed_consistently_in_every_plugin() {
    use specmint::testing::{assert_imports_resolve, files, spec};
    use specmint_plugins::{FakerPlugin, MswPlugin, TsPlugin, ZodPlugin};

    let spec = spec(COLLIDING);
    let cfg = specmint::testing::config(serde_json::json!({
        "plugins": { "ts": true, "faker": true, "msw": { "parser": "faker" }, "zod": true }
    }));
    let files = files(
        &[&TsPlugin, &FakerPlugin, &MswPlugin, &ZodPlugin],
        &spec,
        &cfg,
    );

    let types = &files["types.ts"];
    assert!(types.contains("export type _Date = {"));
    assert!(types.contains("export type _Date_2 = {"));
    assert!(types.contains("export type PetX_2 = {"));
    assert!(types.contains("export type ListThingsStatus200 = PetX_2;"));

    let zod = &files["zod.ts"];
    assert!(zod.contains("export const dateSchema ="));
    assert!(zod.contains("export const date_2Schema ="));
    assert!(zod.contains("export const petX_2Schema ="));
    assert!(zod.contains("z.lazy(() => date_2Schema)"));

    let factories = &files["factories.ts"];
    assert!(factories.contains("export function createDate_2<"));
    assert!(factories.contains("export function createPetX_2<"));
    assert!(factories.contains("return createPetX_2(data);"));

    assert_imports_resolve(&files, &["factories.ts", "handlers.ts"]);
}

#[test]
fn a_predefined_type_name_is_prefixed_in_types_but_not_in_value_names() {
    use specmint::testing::{files, spec};
    use specmint_plugins::{FakerPlugin, TsPlugin, ZodPlugin};

    let spec = spec(
        r##"openapi: 3.0.3
info: { title: predefined, version: "1" }
paths: {}
components:
  schemas:
    string:
      type: object
      properties:
        id: { type: string }
    unknown:
      type: string
      enum: [a, b]
"##,
    );
    let cfg = specmint::testing::config(serde_json::json!({
        "naming": { "schema": { "case": "CamelCase" } },
        "plugins": { "ts": true, "faker": true, "zod": true }
    }));
    let files = files(&[&TsPlugin, &FakerPlugin, &ZodPlugin], &spec, &cfg);

    let types = &files["types.ts"];
    assert!(types.contains("export type _string = {"));
    assert!(types.contains("export const unknown = {"));
    assert!(types.contains("export type _unknownKey ="));
    assert!(files["zod.ts"].contains("export const stringSchema ="));
    assert!(files["zod.ts"].contains("export const unknownSchema ="));
    assert!(files["factories.ts"].contains("export function createString<"));
    assert!(files["factories.ts"].contains("TData extends Partial<_string>"));
}

#[test]
fn factory_names_take_the_configured_case_like_other_value_names() {
    use specmint::testing::{files, spec};
    use specmint_plugins::{FakerPlugin, TsPlugin};

    let spec = spec(
        r##"openapi: 3.0.3
info: { title: cased, version: "1" }
paths: {}
components:
  schemas:
    pet_status: { type: string, enum: [a, b] }
    Owner: { type: object, properties: { status: { $ref: "#/components/schemas/pet_status" } } }
"##,
    );
    let snake = specmint::testing::config(serde_json::json!({
        "plugins": { "ts": true, "faker": { "naming": { "case": "SnakeCase", "prefix": "make_" } } }
    }));
    let factories = &files(&[&TsPlugin, &FakerPlugin], &spec, &snake)["factories.ts"];
    assert!(
        factories.contains("export function make_pet_status("),
        "{factories}"
    );
    assert!(
        factories.contains("export function make_owner<"),
        "{factories}"
    );
}

#[test]
fn names_that_collide_only_in_a_plugins_configured_naming_are_suffixed_in_every_plugin() {
    use specmint::testing::{assert_imports_resolve, files, spec};
    use specmint_plugins::{FakerPlugin, MswPlugin, TsPlugin};

    let spec = spec(
        r##"openapi: 3.0.3
info: { title: configured, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { $ref: "#/components/schemas/APet" }
components:
  schemas:
    Pet: { type: object, properties: { id: { type: string } } }
    APet: { type: object, properties: { pet: { $ref: "#/components/schemas/Pet" } } }
"##,
    );
    let cfg = specmint::testing::config(serde_json::json!({
        "plugins": {
            "ts": true,
            "msw": { "parser": "faker" },
            "faker": {
                "overrides": [
                    { "match": { "kind": "schemaName", "pattern": "^Pet$" }, "naming": { "prefix": "createA" } }
                ]
            }
        }
    }));
    let files = files(&[&TsPlugin, &FakerPlugin, &MswPlugin], &spec, &cfg);

    assert!(files["types.ts"].contains("export type Pet = {"));
    assert!(files["types.ts"].contains("export type APet_2 = {"));
    let factories = &files["factories.ts"];
    assert!(
        factories.contains("export function createAPet<"),
        "{factories}"
    );
    assert!(
        factories.contains("export function createAPet_2<"),
        "{factories}"
    );
    assert_eq!(factories.matches("export function createAPet<").count(), 1);
    assert_imports_resolve(&files, &["factories.ts", "handlers.ts"]);
}
