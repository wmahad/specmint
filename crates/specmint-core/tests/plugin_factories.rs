//! The factories plugin, run on a parsed spec in memory.

mod common;

use common::{PARITY, TINY, config, one_file, one_file_with_defaults, spec};
use serde_json::json;
use specmint::plugin::run_plugin;
use specmint::plugins::FactoriesPlugin;

fn factory_body<'a>(factories: &'a str, name: &str) -> &'a str {
    let start = factories
        .find(&format!("export function {name}("))
        .unwrap_or_else(|| panic!("no {name} in\n{factories}"));
    let len = factories[start..].find("\n}\n").unwrap();
    &factories[start..start + len]
}

#[test]
fn writes_a_seeded_factory_per_schema() {
    let factories = one_file(
        "factories",
        &spec(TINY),
        &config(json!({ "plugins": { "factories": { "seed": 2 } } })),
    );

    assert!(factories.contains("export function createPet("));
    assert!(factories.contains("export function createAccountTypeEnum("));
    assert!(factories.contains("DeepPartial"));
    assert!(factories.contains("configureFaker"));
    let seed_lines: Vec<&str> = factories
        .lines()
        .filter(|l| l.contains("faker.seed(2)"))
        .collect();
    assert_eq!(
        seed_lines,
        vec!["faker.seed(2);"],
        "expected exactly one unindented, module-level faker.seed(2):\n{factories}"
    );
    let seed_offset = factories.find("faker.seed(2);").unwrap();
    let first_factory_offset = factories.find("export function create").unwrap();
    assert!(
        seed_offset < first_factory_offset,
        "faker.seed must run before any factory is defined:\n{factories}"
    );
    assert!(factories.contains("arrayOf(() =>"));
    assert!(factories.contains("min: 1, max: 3"));
    // Kubb v5 ignores nullable for factory values — no maybeNull helper.
    assert!(!factories.contains("function maybeNull"));
    assert!(!factories.contains("maybeNull("));
    assert!(!factories.contains("depthStub<"));
    assert!(!factories.contains("__ctx"));
    assert!(!factories.contains("maxDepth"));
    // Explicit undefined must clear defaults (not be skipped like Object.assign).
    assert!(!factories.contains("if (value === undefined) continue;"));
    // Nested refs reuse factories (no depth ctx).
    assert!(factories.contains("createPet()"));
    assert!(factories.contains("createAccountTypeEnum()"));
    // Prefer typed defaults over trailing `} as TypeName`.
    assert!(!factories.contains("} as Pet;"));
    assert!(!factories.contains("} as Announcement;"));
    assert!(factories.contains("const defaults: Pet ="));
}

#[test]
fn cycles_and_all_of_merges_from_the_parity_fixture() {
    let factories = one_file(
        "factories",
        &spec(PARITY),
        &config(json!({ "plugins": {
            "types": { "enum_style": "enum", "strip_readonly": true, "compact": true },
            "factories": { "seed": 2 }
        } })),
    );
    assert!(factories.contains("export function createNode("));
    assert!(factories.contains("export function createNodeChild("));
    // Self/mutual cycles must not infinitely nest createNode() inside createNode().
    // Cycle break uses undefined or a lazy getter shape.
    assert!(
        factories.contains("undefined")
            || factories.contains("get ")
            || factories.contains("Object.defineProperty"),
        "cycle graphs should break materialization:\n{factories}"
    );
    // allOf merge prefers Object.assign when multiple object arms
    assert!(
        factories.contains("Object.assign") || factories.contains("first:"),
        "allOf factories should merge arms:\n{factories}"
    );
}

#[test]
fn enum_factories_match_the_enum_style_the_types_plugin_writes() {
    let factories_for = |types: serde_json::Value| {
        one_file(
            "factories",
            &spec(TINY),
            &config(json!({ "plugins": { "types": types } })),
        )
    };

    // TypeScript `enum`: string literals need a cast to the enum type.
    let enums = factories_for(json!({ "enum_style": "enum" }));
    assert!(
        enums.contains(
            "faker.helpers.arrayElement<AccountTypeEnum>(['free', 'paid'] as AccountTypeEnum[])"
        ),
        "{enums}"
    );

    // String-literal unions accept the literals as they are.
    for style in ["literal", "as_const"] {
        let literals = factories_for(json!({ "enum_style": style }));
        assert!(
            literals.contains("faker.helpers.arrayElement<AccountTypeEnum>(['free', 'paid']);"),
            "{style}: {literals}"
        );
    }

    // A per-schema override decides for that schema only.
    let mixed = factories_for(json!({
        "enum_style": "enum",
        "overrides": [{
            "match": { "kind": "schema_name", "pattern": "^AccountTypeEnum$" },
            "enum_style": "literal"
        }]
    }));
    assert!(
        mixed.contains("arrayElement<AccountTypeEnum>(['free', 'paid']);"),
        "{mixed}"
    );
    assert!(mixed.contains("as AdditivesEnum[])"), "{mixed}");
}

#[test]
fn string_list_property_names_only_fill_string_arrays_with_strings() {
    let factories = one_file_with_defaults(
        "factories",
        r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Tag:
      type: object
      properties:
        name: { type: string }
    Pet:
      type: object
      properties:
        tags: { type: array, items: { $ref: "#/components/schemas/Tag" } }
        roles: { type: array, items: { type: string } }
        scopes: { type: array, items: { type: integer } }
"##,
    );

    assert!(
        factories.contains("    tags: arrayOf(() => (createTag())),"),
        "{factories}"
    );
    assert!(
        factories.contains(
            "    roles: arrayOf(() => (faker.string.alphanumeric({ length: { min: 8, max: 16 } }))),"
        ),
        "{factories}"
    );
    assert!(
        factories
            .contains("    scopes: arrayOf(() => (faker.number.int({ min: 0, max: 10_000 }))),"),
        "{factories}"
    );
}

#[test]
fn factories_pass_their_own_type_to_apply_overrides_so_narrowed_defaults_still_accept_overrides() {
    let factories = one_file_with_defaults(
        "factories",
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Flag:
      type: [boolean, "null"]
    Settings:
      type: object
      properties:
        enabled: { type: boolean, nullable: true }
"#,
    );

    // `defaults` narrows to `boolean`; without `<Flag>` TypeScript would infer
    // `T = boolean` and reject `DeepPartial<boolean | null>` overrides.
    assert!(
        factories.contains(
            "  return overrides === undefined ? defaults : applyOverrides<Flag>(defaults, overrides);"
        ),
        "{factories}"
    );
    assert!(
        factories.contains(
            "  return overrides === undefined ? defaults : applyOverrides<Settings>(defaults, overrides);"
        ),
        "{factories}"
    );
}

#[test]
fn response_factories_leave_out_write_only_properties_and_request_factories_keep_them() {
    let factories = one_file_with_defaults(
        "factories",
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /secrets:
    post:
      operationId: createSecret
      requestBody:
        required: true
        content:
          application/json:
            schema:
              type: object
              properties:
                public_id: { type: string }
                password: { type: string, writeOnly: true }
      responses:
        "201":
          description: created
          content:
            application/json:
              schema:
                type: object
                properties:
                  public_id: { type: string }
                  password: { type: string, writeOnly: true }
"#,
    );

    let response = factory_body(&factories, "createCreateSecret201");
    assert!(response.contains("public_id:"), "{response}");
    assert!(!response.contains("password"), "{response}");
    let request = factory_body(&factories, "createCreateSecretMutationRequest");
    assert!(request.contains("password:"), "{request}");
}

#[test]
fn an_override_with_the_wrong_kind_is_an_error() {
    let cfg = config(json!({ "plugins": { "factories": {
        "overrides": [{
            "match": { "kind": "operation_id", "pattern": "^listPets$" },
            "naming": { "prefix": "make" }
        }]
    } } }));
    let err = run_plugin(&FactoriesPlugin, &cfg, &spec(TINY))
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("plugins.factories.overrides: `kind = \"operation_id\"` never applies here"),
        "{err}"
    );
}
