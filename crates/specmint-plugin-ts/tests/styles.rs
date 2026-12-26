use serde_json::json;
use specmint::naming::Naming;
use specmint::plugin::{Plugin, PluginContext};
use specmint::testing::{config, one_file, spec};
use specmint_plugin_ts::TsPlugin;

const STYLES: &str = r##"
openapi: 3.0.3
info: { title: styles, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      parameters:
        - { name: status, in: query, schema: { type: string, enum: [available, sold] } }
        - { name: limit, in: query, schema: { type: integer } }
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { type: array, items: { $ref: "#/components/schemas/Pet" } }
components:
  schemas:
    PetStatus: { type: string, enum: [in-progress, HTTP_OK, doneDeal, 1st] }
    Pet:
      type: object
      required: [id]
      properties:
        id: { type: integer }
        status: { $ref: "#/components/schemas/PetStatus" }
        tags: { type: array, items: { type: string } }
        kinds: { type: array, items: { oneOf: [{ type: string }, { type: integer }] } }
"##;

fn types(ts: serde_json::Value) -> String {
    one_file(
        &TsPlugin,
        &spec(STYLES),
        &config(json!({ "plugins": { "ts": ts } })),
    )
}

fn warnings(ts: serde_json::Value) -> Vec<String> {
    let spec = spec(STYLES);
    let cfg = config(json!({ "plugins": { "ts": ts } }));
    let naming = Naming::new(cfg.naming.clone()).unwrap();
    let context = PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &spec,
    };
    TsPlugin.warnings(&context, &["ts"]).unwrap()
}

fn assert_has(types: &str, wanted: &[&str]) {
    for line in wanted {
        assert!(types.contains(line), "missing {line:?} in:\n{types}");
    }
}

#[test]
fn every_enum_style_writes_its_own_shape_for_the_same_schema() {
    assert_has(
        &types(json!({})),
        &[
            "export const petStatus = {\n  'in-progress': 'in-progress',\n  HTTP_OK: 'HTTP_OK',\n  doneDeal: 'doneDeal',\n  '1st': '1st',\n} as const;",
            "export type PetStatusKey = (typeof petStatus)[keyof typeof petStatus];",
            "  status?: PetStatusKey;",
            "export const listPetsQueryStatus = {",
            "  status?: ListPetsQueryStatusKey;",
        ],
    );
    assert_has(
        &types(json!({ "enum": { "type": "enum" } })),
        &[
            "export enum PetStatus {\n  'in-progress' = 'in-progress',\n  HTTP_OK = 'HTTP_OK',\n  doneDeal = 'doneDeal',\n  PetStatus_1st = '1st',\n}",
            "  status?: PetStatus;",
            "export enum ListPetsQueryStatus {",
        ],
    );
    assert_has(
        &types(json!({ "enum": { "type": "constEnum" } })),
        &[
            "export const enum PetStatus {\n  'in-progress' = 'in-progress',",
            "  status?: PetStatus;",
            "export const enum ListPetsQueryStatus {",
        ],
    );
    assert_has(
        &types(json!({ "enum": { "type": "literal" } })),
        &[
            "export type PetStatus = 'in-progress' | 'HTTP_OK' | 'doneDeal' | '1st';",
            "  status?: PetStatus;",
            "export type ListPetsQueryStatus = 'available' | 'sold';",
            "  status?: ListPetsQueryStatus;",
        ],
    );
    let inline = types(json!({ "enum": { "type": "inlineLiteral" } }));
    assert_has(
        &inline,
        &[
            "export type PetStatus = 'in-progress' | 'HTTP_OK' | 'doneDeal' | '1st';",
            "  status?: PetStatus;",
            "  status?: 'available' | 'sold';",
        ],
    );
    assert!(!inline.contains("ListPetsQueryStatus"), "{inline}");
}

#[test]
fn every_key_casing_names_as_const_keys_and_enum_members() {
    for (casing, keys, members) in [
        (
            "none",
            ["'in-progress'", "HTTP_OK", "doneDeal", "'1st'"],
            ["'in-progress'", "HTTP_OK", "doneDeal", "PetStatus_1st"],
        ),
        (
            "screamingSnakeCase",
            ["IN_PROGRESS", "HTTP_OK", "DONE_DEAL", "'1ST'"],
            ["IN_PROGRESS", "HTTP_OK", "DONE_DEAL", "PET_STATUS_1ST"],
        ),
        (
            "snakeCase",
            ["in_progress", "http_ok", "done_deal", "'1st'"],
            ["in_progress", "http_ok", "done_deal", "pet_status_1st"],
        ),
        (
            "pascalCase",
            ["InProgress", "HttpOk", "DoneDeal", "'1st'"],
            ["InProgress", "HttpOk", "DoneDeal", "PetStatus1st"],
        ),
        (
            "camelCase",
            ["inProgress", "httpOk", "doneDeal", "'1st'"],
            ["inProgress", "httpOk", "doneDeal", "petStatus1st"],
        ),
    ] {
        let as_const = types(json!({ "enum": { "keyCasing": casing } }));
        let values = ["'in-progress'", "'HTTP_OK'", "'doneDeal'", "'1st'"];
        let object = keys
            .iter()
            .zip(values)
            .map(|(key, value)| format!("  {key}: {value},\n"))
            .collect::<String>();
        assert_has(
            &as_const,
            &[&format!(
                "export const petStatus = {{\n{object}}} as const;"
            )],
        );
        let enums = types(json!({ "enum": { "type": "enum", "keyCasing": casing } }));
        let body = members
            .iter()
            .zip(values)
            .map(|(member, value)| format!("  {member} = {value},\n"))
            .collect::<String>();
        assert_has(&enums, &[&format!("export enum PetStatus {{\n{body}}}")]);
    }
}

#[test]
fn key_casing_that_merges_two_keys_numbers_the_second() {
    let types = one_file(
        &TsPlugin,
        &spec(
            r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Mode: { type: string, enum: [a-b, a_b, A B] }
"#,
        ),
        &config(json!({ "plugins": { "ts": { "enum": { "keyCasing": "screamingSnakeCase" } } } })),
    );
    assert_has(
        &types,
        &["export const mode = {\n  A_B: 'a-b',\n  A_B_2: 'a_b',\n  A_B_3: 'A B',\n} as const;"],
    );
}

#[test]
fn const_casing_and_type_suffix_name_the_as_const_object_and_key_type() {
    assert_has(
        &types(json!({ "enum": { "constCasing": "pascalCase" } })),
        &[
            "export const PetStatus = {",
            "export type PetStatusKey = (typeof PetStatus)[keyof typeof PetStatus];",
            "  status?: PetStatusKey;",
            "export const ListPetsQueryStatus = {",
        ],
    );
    assert_has(
        &types(json!({ "enum": { "typeSuffix": "Value" } })),
        &[
            "export const petStatus = {",
            "export type PetStatusValue = (typeof petStatus)[keyof typeof petStatus];",
            "  status?: PetStatusValue;",
            "  status?: ListPetsQueryStatusValue;",
        ],
    );
    let merged = types(json!({ "enum": { "constCasing": "pascalCase", "typeSuffix": "" } }));
    assert_has(
        &merged,
        &[
            "export const PetStatus = {",
            "export type PetStatus = (typeof PetStatus)[keyof typeof PetStatus];",
            "  status?: PetStatus;",
            "  status?: ListPetsQueryStatus;",
        ],
    );
}

#[test]
fn a_type_suffix_that_is_not_an_identifier_is_a_config_error() {
    let cfg = config(json!({ "plugins": { "ts": { "enum": { "typeSuffix": "-Key" } } } }));
    let error = specmint_plugin_ts::TsOptions::from_config(&cfg)
        .unwrap()
        .styles()
        .unwrap_err();
    assert!(error.to_string().contains("typeSuffix `-Key`"), "{error}");
}

#[test]
fn enum_options_the_style_does_not_use_are_reported() {
    assert!(warnings(json!({ "enum": { "keyCasing": "camelCase" } })).is_empty());
    let enum_style = warnings(json!({ "enum": {
        "type": "enum", "constCasing": "pascalCase", "typeSuffix": "", "keyCasing": "camelCase"
    } }));
    assert_eq!(
        enum_style,
        [
            "plugins.ts.enum.constCasing has no effect with enum.type `enum`, which writes no `as const` object, so types.ts ignores it",
            "plugins.ts.enum.typeSuffix has no effect with enum.type `enum`, which writes no separate key type, so types.ts ignores it",
        ]
    );
    let literal = warnings(json!({ "enum": { "type": "literal", "keyCasing": "camelCase" } }));
    assert_eq!(
        literal,
        [
            "plugins.ts.enum.keyCasing has no effect with enum.type `literal`, which writes no enum keys, so types.ts ignores it"
        ]
    );
}

#[test]
fn every_optional_type_writes_optional_properties_its_way() {
    for (optional_type, status, query) in [
        (
            "questionToken",
            "  status?: PetStatusKey;",
            "  limit?: number;",
        ),
        (
            "undefined",
            "  status: PetStatusKey | undefined;",
            "  limit: number | undefined;",
        ),
        (
            "questionTokenAndUndefined",
            "  status?: PetStatusKey | undefined;",
            "  limit?: number | undefined;",
        ),
    ] {
        let types = types(json!({ "optionalType": optional_type }));
        assert_has(&types, &["  id: number;", status, query]);
    }
}

#[test]
fn options_stay_optional_where_the_optional_type_would_make_them_required() {
    let undefined = types(json!({ "optionalType": "undefined" }));
    assert_has(
        &undefined,
        &[
            "  body?: undefined;",
            "  query?: ListPetsQuery | undefined;",
        ],
    );
    let question = types(json!({}));
    assert_has(&question, &["  body?: never;", "  query?: ListPetsQuery;"]);
}

#[test]
fn every_array_type_writes_arrays_its_way() {
    assert_has(
        &types(json!({ "arrayType": "array" })),
        &[
            "  tags?: string[];",
            "  kinds?: (string | number)[];",
            "export type ListPetsStatus200 = Pet[];",
        ],
    );
    assert_has(
        &types(json!({ "arrayType": "generic" })),
        &[
            "  tags?: Array<string>;",
            "  kinds?: Array<string | number>;",
            "export type ListPetsStatus200 = Array<Pet>;",
        ],
    );
}

#[test]
fn inline_operations_leave_only_schema_types_in_the_types_file() {
    let exported = types(json!({ "operations": "export" }));
    assert_has(
        &exported,
        &[
            "export type ListPetsOptions = {",
            "export type ListPetsResponses = {",
        ],
    );
    let inline = types(json!({ "operations": "inline" }));
    assert!(!inline.contains("ListPets"), "{inline}");
    assert_has(
        &inline,
        &["export const petStatus = {", "export type Pet = {"],
    );
}

const AWKWARD_KEYS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Direction: { type: integer, enum: [-1, 1] }
    Magic: { type: string, enum: [__proto__, plain] }
"##;

fn awkward_keys(ts: serde_json::Value) -> String {
    one_file(
        &TsPlugin,
        &spec(AWKWARD_KEYS),
        &config(json!({ "plugins": { "ts": ts } })),
    )
}

#[test]
fn a_proto_value_is_an_own_key_of_the_object_and_a_renamed_enum_member() {
    assert_has(
        &awkward_keys(json!({})),
        &["  ['__proto__']: '__proto__',\n  plain: 'plain',"],
    );
    assert_has(
        &awkward_keys(json!({ "enum": { "type": "enum" } })),
        &["  __proto___2 = '__proto__',"],
    );
}

#[test]
fn negative_numbers_keep_their_sign_in_every_key_casing() {
    for (casing, key, member) in [
        ("none", "'-1'", "'Direction_-1'"),
        ("screamingSnakeCase", "MINUS_1", "DIRECTION_MINUS_1"),
        ("snakeCase", "minus_1", "direction_minus_1"),
        ("pascalCase", "Minus1", "DirectionMinus1"),
        ("camelCase", "minus1", "directionMinus1"),
    ] {
        let as_const = awkward_keys(json!({ "enum": { "keyCasing": casing } }));
        assert_has(&as_const, &[&format!("  {key}: -1,\n")]);
        let enums = awkward_keys(json!({ "enum": { "type": "enum", "keyCasing": casing } }));
        assert_has(&enums, &[&format!("  {member} = -1,\n")]);
    }
}

#[test]
fn unset_key_casing_keeps_enum_members_as_the_values_unless_naming_says_otherwise() {
    for style in ["enum", "constEnum"] {
        assert_has(
            &types(json!({ "enum": { "type": style } })),
            &[
                "  'in-progress' = 'in-progress',\n  HTTP_OK = 'HTTP_OK',\n  doneDeal = 'doneDeal',\n  PetStatus_1st = '1st',",
            ],
        );
    }
    for naming in [
        json!({ "enumMember": {} }),
        json!({ "overrides": [{ "match": { "kind": "schemaName", "pattern": "^PetStatus$" }, "enumMember": { "case": "PascalCase" } }] }),
    ] {
        let named = one_file(
            &TsPlugin,
            &spec(STYLES),
            &config(
                json!({ "naming": naming, "plugins": { "ts": { "enum": { "type": "enum" } } } }),
            ),
        );
        assert_has(&named, &["  InProgress = 'in-progress',"]);
    }
}

#[test]
fn an_option_an_override_style_uses_is_not_reported() {
    let used = warnings(json!({
        "enum": { "type": "literal", "constCasing": "pascalCase", "keyCasing": "camelCase", "typeSuffix": "Value" },
        "overrides": [{ "match": { "kind": "schemaName", "pattern": "^PetStatus$" }, "enum": { "type": "asConst" } }]
    }));
    assert!(used.is_empty(), "{used:?}");
    let unused = warnings(json!({
        "enum": { "type": "literal", "constCasing": "pascalCase", "keyCasing": "camelCase" },
        "overrides": [{ "match": { "kind": "schemaName", "pattern": "^PetStatus$" }, "enum": { "type": "enum" } }]
    }));
    assert_eq!(unused.len(), 1, "{unused:?}");
    assert!(
        unused[0].starts_with("plugins.ts.enum.constCasing"),
        "{unused:?}"
    );
}

#[test]
fn casing_keeps_the_decimal_point_and_signs_of_numeric_keys() {
    let spec = spec(
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Ratio: { type: number, enum: [1.5, 15, 1.05, 0.25, -0.25, 0.0000001] }
    Text: { type: string, enum: ["2.5", "25", "-1", "1", "+1", "1e-7", "1e7", "1.2.3", a.b] }
"#,
    );
    let written = |ts: serde_json::Value| {
        one_file(
            &TsPlugin,
            &spec,
            &config(json!({ "plugins": { "ts": ts } })),
        )
    };
    let pascal = [
        "'1_5'",
        "'15'",
        "'1_05'",
        "'0_25'",
        "Minus0_25",
        "'0_0000001'",
        "'2_5'",
        "'25'",
        "Minus1",
        "'1'",
        "Plus1",
        "'1eMinus7'",
        "'1e7'",
        "'1_2_3'",
        "AB",
    ];
    let camel = pascal.map(|key| match key {
        "Minus0_25" => "minus0_25",
        "Minus1" => "minus1",
        "Plus1" => "plus1",
        "AB" => "aB",
        other => other,
    });
    for (casing, keys) in [("pascalCase", pascal), ("camelCase", camel)] {
        let as_const = written(json!({ "enum": { "keyCasing": casing } }));
        for key in keys {
            assert_has(&as_const, &[&format!("  {key}: ")]);
        }
        assert!(!as_const.contains("_2: "), "{as_const}");
    }
    for style in ["enum", "constEnum"] {
        let enums = written(json!({ "enum": { "type": style, "keyCasing": "pascalCase" } }));
        assert_has(
            &enums,
            &[
                "  Ratio1_5 = 1.5,",
                "  Ratio15 = 15,",
                "  Ratio1_05 = 1.05,",
                "  Ratio0_25 = 0.25,",
                "  RatioMinus0_25 = -0.25,",
                "  Ratio0_0000001 = 0.0000001,",
                "  Text2_5 = '2.5',",
                "  TextMinus1 = '-1',",
            ],
        );
    }
}
