use serde_json::json;
use specmint::testing::{PARITY, TINY, config, one_file, spec};
use specmint_plugin_ts::TypesPlugin;

#[test]
fn writes_enums_schemas_and_operation_types() {
    let types = one_file(
        &TypesPlugin,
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
    assert!(types.contains("Free = 'free'"));
    assert!(types.contains("NoAdditives = 'no_additives'"));
    assert!(types.contains("export type CardTypeDocumentDiscriminator = 'document'"));
    assert!(types.contains("export type Pet = {"));
    assert!(types.contains("export type ListPetsQueryParams"));
    assert!(types.contains("export type ListPetsQueryResponse = ListPets200"));
    assert!(types.contains("export type CreatePetMutationResponse = CreatePet201"));
    assert!(types.contains("export type ListPets400"));
}

#[test]
fn writes_interfaces_when_syntax_is_interface() {
    let types = one_file(
        &TypesPlugin,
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
        &TypesPlugin,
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
        types.contains("export type TableConfig = any"),
        "bare object schema should be any:\n{types}"
    );
    assert!(types.contains("table_config?: any | null") || types.contains("table_config?: any"));

    assert!(
        types.contains("(EvidenceRequirement & { type: 'evidence' })")
            && types.contains("(DataRequirement & { type: 'data' })"),
        "discriminator mapping must narrow arms:\n{types}"
    );
    assert!(
        types.contains(
            "((EvidenceRequirement & { type: 'evidence' }) | (DataRequirement & { type: 'data' }))[]"
        ) || types.contains(
            "((DataRequirement & { type: 'data' }) | (EvidenceRequirement & { type: 'evidence' }))[]"
        ),
        "array of discriminated union must parenthesize:\n{types}"
    );

    assert!(
        types.contains("export type GetNodePathParams") && types.contains("nodeId: string"),
        "path-item parameter $ref must resolve:\n{types}"
    );
    assert!(
        types.contains("export type GetNode200"),
        "response $ref must resolve to schema type:\n{types}"
    );

    assert!(
        types.contains("type_ids?: string[]"),
        "array item nullable should not become (string | null)[]:\n{types}"
    );
    assert!(
        !types.contains("(string | null)[]"),
        "must not emit array-of-nullables:\n{types}"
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
        .find("export type CreateEntityMutationRequest")
        .unwrap_or_else(|| panic!("missing CreateEntityMutationRequest:\n{types}"));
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
        types.contains("export type GetNodeHeaderParams")
            && types.contains("'X-Client-Token'?: string"),
        "header parameters should emit HeaderParams:\n{types}"
    );

    assert!(
        types.contains("export type NullEnum = null"),
        "NullEnum should be null, not never:\n{types}"
    );
    assert!(
        types.contains("Open = 'open'")
            && types.contains("Closed = 'closed'")
            && !types.contains("Null = null"),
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
        .find("export type GetSecretInline200")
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
    let files = specmint::testing::files(&[&TypesPlugin], &spec(TINY), &cfg);
    assert_eq!(files.keys().collect::<Vec<_>>(), ["api-types.ts"]);
}
