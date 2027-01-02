use serde_json::json;
use specmint::naming::Naming;
use specmint::plugin::{Plugin, PluginContext};
use specmint::testing::{
    AWKWARD_NAMES, DISCRIMINATORS, PARITY, TINY, config, one_file, propagated_spec, spec,
};
use specmint_plugin_ts::TsPlugin;

#[test]
fn writes_enums_schemas_and_operation_types() {
    let types = one_file(
        &TsPlugin,
        &spec(TINY),
        &config(json!({
            "naming": { "schema": { "case": "PascalCase" } },
            "plugins": { "ts": {
                "enum": { "type": "enum" },
                "stripReadonly": true,
                "compact": true,
                "overrides": [{
                    "match": { "kind": "schemaName", "pattern": "Discriminator$" },
                    "enum": { "type": "literal" }
                }]
            } }
        })),
    );

    assert!(types.contains("export enum AccountTypeEnum"));
    assert!(types.contains("free = 'free'"));
    assert!(types.contains("no_additives = 'no_additives'"));
    assert!(types.contains("export type CardTypeDocumentDiscriminator = 'document'"));
    assert!(types.contains("export type Pet = {"));
    assert!(types.contains("export type ListPetsQuery"));
    assert!(types.contains("export type ListPetsResponse = ListPetsStatus200"));
    assert!(types.contains("export type CreatePetResponse = CreatePetStatus201"));
    assert!(types.contains("export type ListPetsStatus400"));
}

#[test]
fn writes_interfaces_when_syntax_is_interface() {
    let types = one_file(
        &TsPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "ts": {
            "syntaxType": "interface", "enum": { "type": "enum" }, "compact": true
        } } })),
    );
    assert!(types.contains("export interface Pet {"));
    assert!(types.contains("export enum AccountTypeEnum"));
}

#[test]
fn parity_fixture_covers_kubb_critical_behaviors() {
    let types = one_file(
        &TsPlugin,
        &spec(PARITY),
        &config(json!({ "plugins": { "ts": {
            "enum": { "type": "enum" }, "stripReadonly": true, "compact": true
        } } })),
    );

    assert!(
        types.contains("type: 'evidence'"),
        "const discriminator should emit a required literal:\n{types}"
    );
    assert!(types.contains("type: 'data'"));

    assert!(
        types.contains("export type TableConfig = unknown"),
        "bare object schema should be unknown:\n{types}"
    );
    assert!(types.contains("table_config?: unknown"));

    assert!(
        types.contains("requirements?: (EvidenceRequirement | DataRequirement)[]"),
        "members whose const already names their mapping stay as written, and the array parenthesizes the union:\n{types}"
    );

    assert!(
        types.contains("export type GetNodePath") && types.contains("nodeId: string"),
        "path-item parameter $ref must resolve:\n{types}"
    );
    assert!(
        types.contains("export type GetNodeStatus200"),
        "response $ref must resolve to schema type:\n{types}"
    );

    assert!(
        types.contains("type_ids?: (string | null)[]"),
        "nullable array items keep their null:\n{types}"
    );

    assert!(
        types.contains("enforced?: boolean | null"),
        "type: null arm must become | null:\n{types}"
    );
    assert!(
        types.contains("status?: string | null"),
        "ref/primitive + null anyOf must become | null:\n{types}"
    );
    assert!(
        !types.contains("boolean | any") && !types.contains("string | any"),
        "type: null must not become any:\n{types}"
    );

    assert!(
        types.contains("export type Entity = {") && types.contains("id: string"),
        "Entity response should keep id:\n{types}"
    );

    let request_idx = types
        .find("export type CreateEntityBody")
        .unwrap_or_else(|| panic!("missing CreateEntityBody:\n{types}"));
    let request_slice = &types[request_idx..];
    let request_end = request_slice
        .find("\nexport ")
        .unwrap_or(request_slice.len().min(400));
    let request_slice = &request_slice[..request_end];
    assert!(
        !request_slice.contains("id:"),
        "strip_readonly should omit id from request:\n{request_slice}"
    );
    assert!(
        request_slice.contains("name:"),
        "request should still include name:\n{request_slice}"
    );
    assert!(
        request_slice.contains("languages?: LanguageEnum[]"),
        "strip_readonly must keep enum $ref aliases (not inline 'en' | 'nl'[]):\n{request_slice}"
    );

    assert!(
        types.contains("export type GetNodeHeaders") && types.contains("'X-Client-Token'?: string"),
        "header parameters should emit Headers:\n{types}"
    );

    assert!(
        types.contains("export type NullEnum = null"),
        "NullEnum should be null, not never:\n{types}"
    );
    assert!(
        types.contains("open = 'open'")
            && types.contains("closed = 'closed'")
            && !types.contains("null = null"),
        "enum-with-null should strip null members:\n{types}"
    );
    assert!(
        types.contains("export type MultiTypeFlag = boolean | null"),
        "type:[boolean,null] should become boolean | null:\n{types}"
    );
    assert!(
        types.contains("export type WrappedName = string"),
        "single-member allOf should flatten:\n{types}"
    );
    assert!(
        types.contains("export type MergedProfile = {")
            && types.contains("first: string")
            && types.contains("last?: string"),
        "adjacent allOf objects should merge:\n{types}"
    );

    assert!(
        types.contains("export type SecretBundle = {") && types.contains("password?: string"),
        "named schemas must keep writeOnly fields:\n{types}"
    );
    let inline_idx = types
        .find("export type GetSecretInlineStatus200")
        .expect("inlined response type");
    let inline_slice = &types[inline_idx..];
    let inline_end = inline_slice
        .find("\nexport ")
        .unwrap_or(inline_slice.len().min(400));
    let inline_slice = &inline_slice[..inline_end];
    assert!(
        inline_slice.contains("public_id: string") && !inline_slice.contains("password"),
        "inlined response must omit writeOnly:\n{inline_slice}"
    );
}

#[test]
fn a_custom_file_name_is_the_file_it_writes() {
    let cfg = config(json!({ "plugins": { "ts": { "output": { "path": "api-types.ts" } } } }));
    let files = specmint::testing::files(&[&TsPlugin], &spec(TINY), &cfg);
    assert_eq!(files.keys().collect::<Vec<_>>(), ["api-types.ts"]);
}

const ENUM_SPEC: &str = r##"
openapi: 3.0.3
info: { title: enums, version: "1" }
paths: {}
components:
  schemas:
    PetStatus:
      type: string
      enum: [available, pending, sold]
    ProxyHostALPN:
      type: string
      enum: ["", h3, "http/1.1"]
    Default:
      type: integer
      enum: [1, 2]
    Mode:
      type: string
      enum: [only]
    Status:
      type: string
      const: active
    Pet:
      type: object
      required: [status]
      properties:
        status:
          $ref: "#/components/schemas/PetStatus"
        history:
          type: array
          items:
            $ref: "#/components/schemas/PetStatus"
"##;

fn enum_types(ts: serde_json::Value) -> String {
    one_file(
        &TsPlugin,
        &spec(ENUM_SPEC),
        &config(json!({ "plugins": { "ts": ts } })),
    )
}

#[test]
fn enums_default_to_an_as_const_object_with_a_key_type_like_kubb() {
    let types = enum_types(json!({ "compact": false }));

    assert!(
        types.contains(
            "export const petStatus = {\n  available: 'available',\n  pending: 'pending',\n  sold: 'sold',\n} as const;\n\nexport type PetStatusKey = (typeof petStatus)[keyof typeof petStatus];\n"
        ),
        "{types}"
    );
    assert!(
        types.contains("  status: PetStatusKey;") && types.contains("  history?: PetStatusKey[];"),
        "references use the Key type:\n{types}"
    );
    assert!(!types.contains("export enum"), "{types}");
}

#[test]
fn as_const_names_and_keys_follow_kubb_casing_and_quoting() {
    let types = enum_types(json!({ "enum": { "type": "asConst" } }));

    assert!(
        types.contains(
            "export const proxyHostALPN = {\n  '': '',\n  h3: 'h3',\n  'http/1.1': 'http/1.1',\n} as const;"
        ),
        "{types}"
    );
    assert!(
        types.contains("export const _default = {\n  '1': 1,\n  '2': 2,\n} as const;"),
        "{types}"
    );
    assert!(
        types.contains("export type DefaultKey = (typeof _default)[keyof typeof _default];"),
        "{types}"
    );
    assert!(
        types.contains("export const mode = {\n  only: 'only',\n} as const;"),
        "a single-value enum is still an enum:\n{types}"
    );
    assert!(
        types.contains("export type Status = 'active';")
            && !types.contains("export type StatusKey"),
        "a const is a literal type, as in kubb:\n{types}"
    );
}

#[test]
fn enum_and_literal_styles_still_write_their_own_shapes() {
    let enums = enum_types(json!({ "enum": { "type": "enum" } }));
    assert!(enums.contains("export enum PetStatus {"), "{enums}");
    assert!(enums.contains("  status: PetStatus;"), "{enums}");
    assert!(!enums.contains("as const"), "{enums}");

    let literals = enum_types(json!({ "enum": { "type": "literal" } }));
    assert!(
        literals.contains("export type PetStatus = 'available' | 'pending' | 'sold';"),
        "{literals}"
    );
    assert!(literals.contains("  status: PetStatus;"), "{literals}");
    assert!(!literals.contains("as const"), "{literals}");
}

const INLINE_AND_NULLABLE_ENUM_SPEC: &str = r##"
openapi: 3.0.3
info: { title: inline enums, version: "1" }
paths:
  /pets:
    get:
      operationId: findPets
      parameters:
        - name: status
          in: query
          schema:
            type: string
            enum: [available, sold]
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema:
                $ref: "#/components/schemas/NullableKind"
        "400":
          description: bad
          content:
            application/json:
              schema:
                type: object
                required: [error_code]
                properties:
                  error_code:
                    type: string
                    enum: [invalid, missing]
components:
  schemas:
    NullableKind:
      type: string
      nullable: true
      enum: [a, b, null]
    Pet:
      type: object
      required: [kind]
      properties:
        kind:
          $ref: "#/components/schemas/NullableKind"
        kinds:
          type: array
          items:
            $ref: "#/components/schemas/NullableKind"
"##;

fn inline_enum_types(ts: serde_json::Value) -> String {
    one_file(
        &TsPlugin,
        &spec(INLINE_AND_NULLABLE_ENUM_SPEC),
        &config(json!({ "plugins": { "ts": ts } })),
    )
}

#[test]
fn inline_parameter_and_error_code_enums_are_as_const_objects_by_default() {
    let types = inline_enum_types(json!({}));

    assert!(
        types.contains(
            "export const findPetsQueryStatus = {\n  available: 'available',\n  sold: 'sold',\n} as const;\nexport type FindPetsQueryStatusKey = (typeof findPetsQueryStatus)[keyof typeof findPetsQueryStatus];"
        ),
        "{types}"
    );
    assert!(
        types.contains("  status?: FindPetsQueryStatusKey;"),
        "{types}"
    );
    assert!(
        types.contains("export const findPetsStatus400ErrorCode = {")
            && types.contains("  error_code: FindPetsStatus400ErrorCodeKey;"),
        "{types}"
    );
    assert!(!types.contains("export enum"), "{types}");
}

#[test]
fn inline_enums_follow_the_enum_const_enum_and_literal_styles() {
    let enums = inline_enum_types(json!({ "enum": { "type": "enum" } }));
    assert!(
        enums.contains("export enum FindPetsQueryStatus {")
            && enums.contains("  status?: FindPetsQueryStatus;")
            && enums.contains("export enum FindPetsStatus400ErrorCode {"),
        "{enums}"
    );
    let const_enums = inline_enum_types(json!({ "enum": { "type": "constEnum" } }));
    assert!(
        const_enums.contains("export const enum FindPetsQueryStatus {")
            && const_enums.contains("export const enum FindPetsStatus400ErrorCode {"),
        "{const_enums}"
    );
    let literals = inline_enum_types(json!({ "enum": { "type": "literal" } }));
    assert!(
        literals.contains("export type FindPetsQueryStatus = 'available' | 'sold';")
            && literals.contains("  status?: FindPetsQueryStatus;")
            && literals.contains("export type FindPetsStatus400ErrorCode = 'invalid' | 'missing';")
            && literals.contains("  error_code: FindPetsStatus400ErrorCode;"),
        "{literals}"
    );
}

#[test]
fn inline_literal_writes_inline_enums_as_unions_where_they_are_used() {
    let types = inline_enum_types(json!({ "enum": { "type": "inlineLiteral" } }));
    assert!(
        types.contains("  status?: 'available' | 'sold';")
            && types.contains("  error_code: 'invalid' | 'missing';"),
        "{types}"
    );
    assert!(
        !types.contains("FindPetsQueryStatus") && !types.contains("ErrorCode"),
        "{types}"
    );
    assert!(
        types.contains("export type NullableKind = 'a' | 'b' | null;")
            && types.contains("  kind: NullableKind;"),
        "a named enum schema stays a named literal type:\n{types}"
    );
}

#[test]
fn a_nullable_as_const_enum_adds_null_where_kubb_merges_the_reference() {
    let types = inline_enum_types(json!({}));

    assert!(
        types.contains(
            "export type NullableKindKey = (typeof nullableKind)[keyof typeof nullableKind];"
        ),
        "the Key type itself stays without null:\n{types}"
    );
    assert!(types.contains("  kind: NullableKindKey | null;"), "{types}");
    assert!(
        types.contains("  kinds?: (NullableKindKey | null)[];"),
        "array items take the null their zod schema accepts:\n{types}"
    );
    assert!(
        types.contains("export type FindPetsStatus200 = NullableKindKey | null;"),
        "{types}"
    );
}

#[test]
fn an_inline_enum_named_like_a_schema_gets_a_number_instead_of_a_second_declaration() {
    let types = one_file(
        &TsPlugin,
        &spec(
            r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets:
    get:
      operationId: findPets
      parameters:
        - { name: status, in: query, schema: { type: string, enum: [available, sold] } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
components:
  schemas:
    FindPetsQueryStatusKey: { type: string }
"#,
        ),
        &config(json!({})),
    );

    assert_eq!(
        types
            .matches("export type FindPetsQueryStatusKey =")
            .count(),
        1,
        "{types}"
    );
    assert!(
        types.contains("export type FindPetsQueryStatus_2Key = ")
            && types.contains("  status?: FindPetsQueryStatus_2Key;"),
        "{types}"
    );
}

const NULLABLE_ITEMS_30: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Tag:
      type: object
      properties:
        name: { type: string }
    Names:
      type: array
      items: { type: integer, nullable: true }
    Pet:
      type: object
      properties:
        names:
          type: array
          items: { type: string, nullable: true }
        maybeNames:
          type: array
          nullable: true
          items: { type: string, nullable: true }
        tags:
          type: array
          items:
            allOf: [{ $ref: "#/components/schemas/Tag" }]
            nullable: true
        inlineObjs:
          type: array
          items: { type: object, nullable: true, properties: { a: { type: integer } } }
        grid:
          type: array
          items: { type: array, nullable: true, items: { type: number } }
        anys:
          type: array
          items: { oneOf: [{ type: string }, { type: integer }], nullable: true }
"##;

const NULLABLE_ITEMS_31: &str = r##"
openapi: 3.1.0
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Tag:
      type: object
      properties:
        name: { type: string }
    Names:
      type: array
      items: { type: [integer, "null"] }
    Pet:
      type: object
      properties:
        names:
          type: array
          items: { type: [string, "null"] }
        maybeNames:
          type: [array, "null"]
          items: { type: [string, "null"] }
        tags:
          type: array
          items:
            anyOf: [{ $ref: "#/components/schemas/Tag" }, { type: "null" }]
        inlineObjs:
          type: array
          items: { type: [object, "null"], properties: { a: { type: integer } } }
        grid:
          type: array
          items: { type: [array, "null"], items: { type: number } }
        anys:
          type: array
          items: { oneOf: [{ type: string }, { type: integer }, { type: "null" }] }
"##;

#[test]
fn nullable_array_items_keep_their_null_as_kubb_v5_writes_them() {
    for yaml in [NULLABLE_ITEMS_30, NULLABLE_ITEMS_31] {
        let types = one_file(&TsPlugin, &spec(yaml), &config(json!({})));

        for expected in [
            "export type Names = (number | null)[];",
            "  names?: (string | null)[];",
            "  maybeNames?: (string | null)[] | null;",
            "  tags?: (Tag | null)[];",
            "  inlineObjs?: ({\n  a?: number;\n} | null)[];",
            "  grid?: (number[] | null)[];",
            "  anys?: (string | number | null)[];",
        ] {
            assert!(types.contains(expected), "missing {expected:?}:\n{types}");
        }
    }
}

#[test]
fn nested_nullable_arrays_and_inline_enum_items_keep_their_null() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Pet:
      type: object
      properties:
        nested:
          type: array
          items:
            type: array
            nullable: true
            items: { type: string, nullable: true }
        kinds:
          type: array
          items: { type: string, enum: [a, b], nullable: true }
"##;
    let types = one_file(&TsPlugin, &spec(yaml), &config(json!({})));
    assert!(
        types.contains("  nested?: ((string | null)[] | null)[];"),
        "{types}"
    );
    assert!(types.contains("  kinds?: ('a' | 'b' | null)[];"), "{types}");
}

#[test]
fn a_ref_item_to_a_nullable_component_stays_a_plain_array_even_when_stripping_readonly() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets:
    post:
      operationId: createPet
      requestBody:
        content:
          application/json:
            schema:
              type: object
              properties:
                tags:
                  type: array
                  items: { $ref: "#/components/schemas/Tag" }
                labels:
                  type: array
                  items: { $ref: "#/components/schemas/Label" }
      responses:
        "200": { description: ok }
components:
  schemas:
    Tag:
      type: string
      nullable: true
    Label:
      type: object
      nullable: true
      properties:
        name: { type: string }
    Pet:
      type: object
      properties:
        tags:
          type: array
          items: { $ref: "#/components/schemas/Tag" }
"##;
    let types = one_file(&TsPlugin, &spec(yaml), &config(json!({})));
    assert!(types.contains("  tags?: Tag[];"), "{types}");
    assert!(!types.contains("(Tag)[]"), "{types}");
    assert!(
        types.contains("  tags?: Tag[];\n  labels?: ({\n  name?: string;\n} | null)[];"),
        "{types}"
    );
}

#[test]
fn awkward_names_give_valid_type_names_and_enum_members() {
    let types = one_file(
        &TsPlugin,
        &spec(AWKWARD_NAMES),
        &config(json!({
            "naming": { "enumMember": {} },
            "plugins": { "ts": { "enum": { "type": "enum" } } }
        })),
    );
    for line in [
        "export type _409 = string;",
        "export type _Date = string;",
        "export type Ñandú = string;",
        "export type _404LookupResponse = _404LookupStatus200;",
        "  'x-total'?: number;",
        "  AB = 'a-b',",
        "  AB_2 = 'a_b',",
        "  AB_3 = 'AB',",
        "  Status1st = '1st',",
        "  _ = '',",
        "  Status1 = '-1',",
        "  Status1_2 = ' 1',",
        "  $ref = '$ref',",
        "  Ñandú = 'ñandú',",
        "  'A.b' = 'a.b',",
        "  Class = 'class',",
        "  'Value-2' = -2,",
    ] {
        assert!(types.contains(line), "missing {line:?} in:\n{types}");
    }
}

const BOOLEAN_ENUM_SPEC: &str = r##"
openapi: 3.0.3
info: { title: boolean enums, version: "1" }
paths:
  /things:
    get:
      operationId: findThings
      parameters:
        - name: on
          in: query
          schema: { type: boolean, enum: [true, false] }
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Holder" }
components:
  schemas:
    Flag: { type: boolean, enum: [true] }
    Mixed: { enum: [a, 1, true] }
    Word: { type: string, enum: [a, b] }
    Holder:
      type: object
      properties:
        flag: { $ref: "#/components/schemas/Flag" }
        mixed: { $ref: "#/components/schemas/Mixed" }
        word: { $ref: "#/components/schemas/Word" }
"##;

fn boolean_enum_types(style: &str) -> String {
    one_file(
        &TsPlugin,
        &spec(BOOLEAN_ENUM_SPEC),
        &config(json!({ "plugins": { "ts": { "enum": { "type": style } } } })),
    )
}

#[test]
fn an_enum_with_a_boolean_value_is_an_as_const_object_under_the_enum_style() {
    let types = boolean_enum_types("enum");

    assert!(
        types.contains("export const flag = {\n  true: true,\n} as const;")
            && types.contains("export type FlagKey = (typeof flag)[keyof typeof flag];"),
        "{types}"
    );
    assert!(
        types.contains("export const mixed = {\n  a: 'a',\n  '1': 1,\n  true: true,\n} as const;"),
        "{types}"
    );
    assert!(
        types.contains("  flag?: FlagKey;") && types.contains("  mixed?: MixedKey;"),
        "{types}"
    );
    assert!(
        types.contains("export enum Word {") && types.contains("  word?: Word;"),
        "{types}"
    );
    assert!(!types.contains("True = true"), "{types}");
}

#[test]
fn an_inline_enum_with_a_boolean_value_is_an_as_const_object_under_the_enum_and_as_const_styles() {
    for style in ["enum", "constEnum", "asConst"] {
        let types = boolean_enum_types(style);
        assert!(
            types.contains(
                "export const findThingsQueryOn = {\n  true: true,\n  false: false,\n} as const;"
            ) && types.contains("  on?: FindThingsQueryOnKey;"),
            "{style}: {types}"
        );
        assert!(!types.contains("True = true"), "{style}: {types}");
    }
    let literals = boolean_enum_types("literal");
    assert!(
        literals.contains("export type FindThingsQueryOn = true | false;")
            && literals.contains("  on?: FindThingsQueryOn;"),
        "{literals}"
    );
}

fn discriminator_types(spec: &specmint::adapter::ParsedSpec, ts: serde_json::Value) -> String {
    one_file(&TsPlugin, spec, &config(json!({ "plugins": { "ts": ts } })))
}

#[test]
fn a_discriminated_union_narrows_each_member_with_its_tag_in_member_order() {
    let types = discriminator_types(&spec(DISCRIMINATORS), json!({}));
    for line in [
        "export type Payment = (CardPayment & { method: 'card' }) | (WalletPayment & { method: 'wallet' });",
        "export type Pet = (Dog & { 'pet-type': 'Dog' }) | (Cat & { 'pet-type': 'Cat' });",
        "export type Shape = Circle | Square | (Triangle & { shape: 'tri' });",
        "export type Note = (Memo & { kind: 'note' }) | (Label & { kind: 'label' }) | string;",
        "export type Event = ((Click & { type: 'click' }) | (Scroll & { type: 'scroll' })) & {",
    ] {
        assert!(types.contains(line), "missing {line:?} in:\n{types}");
    }
}

#[test]
fn a_child_of_a_discriminated_base_carries_its_tag() {
    let types = discriminator_types(&spec(DISCRIMINATORS), json!({}));
    assert!(
        types.contains("export type Car = Vehicle & {\n  seats: number;\n  kind: 'car';\n};"),
        "{types}"
    );
    assert!(
        types.contains("export type Bike = Vehicle & {\n  gears?: number;\n  kind: 'Bike';\n};"),
        "{types}"
    );
}

#[test]
fn a_tag_on_a_typescript_enum_property_names_the_enum_member() {
    let types = discriminator_types(&spec(DISCRIMINATORS), json!({ "enum": { "type": "enum" } }));
    assert!(
        types.contains(
            "export type Shape = Circle | Square | (Triangle & { shape: ShapeKind.tri });"
        ),
        "{types}"
    );
}

#[test]
fn propagate_moves_each_tag_into_the_member_and_keeps_the_union_plain() {
    let types = discriminator_types(&propagated_spec(DISCRIMINATORS), json!({}));
    for line in [
        "export type Payment = CardPayment | WalletPayment;",
        "export type CardPayment = {\n  method: 'card';\n  last4: string;\n};",
        "export type Pet = Dog | Cat;",
        "export type Shape = Circle | Square | Triangle;",
        "export type Triangle = {\n  shape: 'tri';\n",
        "export type Note = (Memo & { kind: 'note' }) | Label | string;",
        "export type Label = {\n  name?: string;\n  kind: 'label';\n};",
    ] {
        assert!(types.contains(line), "missing {line:?} in:\n{types}");
    }
}

const INDEXED: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Counts: { type: object, required: [name], properties: { name: { type: string }, nickname: { type: string } }, additionalProperties: { type: integer } }
    Loose: { type: object, required: [label], properties: { label: { type: string } }, additionalProperties: { type: string } }
"##;

#[test]
fn an_index_signature_covers_the_properties_beside_it() {
    for syntax in ["type", "interface"] {
        let types = one_file(
            &TsPlugin,
            &spec(INDEXED),
            &config(json!({ "plugins": { "ts": { "syntaxType": syntax } } })),
        );
        assert!(
            types.contains("  [key: string]: number | string | undefined;"),
            "{types}"
        );
        assert!(types.contains("  [key: string]: string;"), "{types}");
    }
}

#[test]
fn a_widened_index_signature_is_reported() {
    let spec = spec(INDEXED);
    let config = config(json!({ "plugins": { "ts": true } }));
    let naming = Naming::new(config.naming.clone()).expect("naming");
    let context = PluginContext {
        config: &config,
        naming: &naming,
        spec: &spec,
    };
    let warnings = TsPlugin.warnings(&context, &["ts"]).expect("warnings");

    assert_eq!(
        warnings,
        vec!["Counts has additionalProperties beside properties of another type, so types.ts widens its index signature to their types: an extra key of one of those types type-checks".to_string()]
    );
}

const TYPE_LISTS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Nulls: { type: array, items: { type: ["null"] } }
    One: { type: [string] }
    Several: { type: [string, integer, "null"], minLength: 2, minimum: 5 }
    Plain: { type: [string, boolean] }
    Mixed:
      type: [object, array, "null"]
      required: [name]
      properties: { name: { type: string } }
      items: { type: [integer, string] }
    Numbers: { type: [integer, number, "null"], minimum: 1 }
    Listed: { type: array, items: { type: [string, integer, "null"], enum: [a, 1, null] } }
    Either: { type: [string, integer], oneOf: [{ type: string }, { type: integer }] }
"##;

#[test]
fn a_type_list_is_a_union_of_its_types() {
    let types = one_file(&TsPlugin, &spec(TYPE_LISTS), &config(json!({})));
    for expected in [
        "export type Nulls = null[];",
        "export type One = string;",
        "export type Several = string | number | null;",
        "export type Plain = string | boolean;",
        "export type Mixed = {\n  name: string;\n} | (number | string)[] | null;",
        "export type Numbers = number | null;",
        "export type Listed = ('a' | 1 | null)[];",
        "export type Either = string | number;",
    ] {
        assert!(types.contains(expected), "missing {expected:?}:\n{types}");
    }
}

#[test]
fn example_data_that_looks_like_a_schema_is_kept_as_written() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { type: object }
              example: { type: [string, integer], const: 1, exclusiveMinimum: 3 }
"##;
    let spec = spec(yaml);
    let examples: Vec<_> = spec.operations[0].response_content["200"][0]
        .examples
        .iter()
        .filter_map(|example| example.value.clone())
        .collect();
    assert_eq!(
        examples,
        [json!({ "type": ["string", "integer"], "const": 1, "exclusiveMinimum": 3 })]
    );
}

#[test]
fn a_property_named_const_is_a_property() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Token:
      type: object
      properties: { const: { type: string }, kind: { const: word } }
"##;
    let types = one_file(&TsPlugin, &spec(yaml), &config(json!({})));
    assert!(
        types.contains("export type Token = {\n  const?: string;\n  kind: 'word';\n};"),
        "{types}"
    );
}

const RECURSIVE_MAPS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /map:
    get:
      operationId: getMap
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { type: object, additionalProperties: { $ref: "#/components/schemas/Map" } } } }
components:
  schemas:
    Map: { type: object, additionalProperties: { $ref: "#/components/schemas/Map" } }
    A: { type: object, additionalProperties: { $ref: "#/components/schemas/Alias" } }
    Alias: { $ref: "#/components/schemas/B" }
    B: { type: object, nullable: true, additionalProperties: { $ref: "#/components/schemas/A" } }
    Union:
      oneOf:
        - { type: object, additionalProperties: { type: string } }
        - { type: object, additionalProperties: { $ref: "#/components/schemas/Union" } }
    All:
      allOf:
        - { $ref: "#/components/schemas/Texts" }
        - { type: object, additionalProperties: { $ref: "#/components/schemas/All" } }
    Nested: { type: object, additionalProperties: { type: object, additionalProperties: { $ref: "#/components/schemas/Nested" } } }
    Texts: { type: object, additionalProperties: { type: string } }
    Maps: { type: object, additionalProperties: { $ref: "#/components/schemas/Map" } }
    Lists: { type: object, additionalProperties: { type: array, items: { $ref: "#/components/schemas/Lists" } } }
    Tree: { type: object, properties: { kids: { type: object, additionalProperties: { $ref: "#/components/schemas/Tree" } } } }
    Merged:
      allOf:
        - { type: object, properties: { a: { type: string } } }
        - { type: object, additionalProperties: { $ref: "#/components/schemas/MergedMap" } }
    MergedMap: { type: object, additionalProperties: { $ref: "#/components/schemas/Merged" } }
"##;

#[test]
fn a_map_that_closes_a_cycle_is_an_index_signature_and_every_other_map_a_record() {
    let types = one_file(
        &TsPlugin,
        &spec(RECURSIVE_MAPS),
        &config(json!({ "plugins": { "ts": true } })),
    );
    for line in [
        "export type Map = { [key: string]: Map };",
        "export type A = { [key: string]: Alias };",
        "export type B = { [key: string]: A } | null;",
        "export type Union = Record<string, string> | { [key: string]: Union };",
        "export type All = Texts & { [key: string]: All };",
        "export type Nested = { [key: string]: { [key: string]: Nested } };",
        "export type Texts = Record<string, string>;",
        "export type Maps = Record<string, Map>;",
        "export type Lists = Record<string, Lists[]>;",
        "  kids?: Record<string, Tree>;",
        "export type MergedMap = Record<string, Merged>;",
        "export type GetMapStatus200 = Record<string, Map>;",
    ] {
        assert!(types.contains(line), "{line}\n{types}");
    }
}

#[test]
fn a_map_written_as_an_interface_breaks_the_cycle_for_the_others() {
    let types = one_file(
        &TsPlugin,
        &spec(RECURSIVE_MAPS),
        &config(
            json!({ "plugins": { "ts": { "syntaxType": "interface", "arrayType": "generic" } } }),
        ),
    );
    for line in [
        "export interface Map {\n  [key: string]: Map;\n}",
        "export type B = Record<string, A> | null;",
        "export type Union = Record<string, string> | { [key: string]: Union };",
        "  [key: string]: Array<Lists>;",
    ] {
        assert!(types.contains(line), "{line}\n{types}");
    }
}
