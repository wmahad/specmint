use std::collections::BTreeMap;

use serde_json::json;
use specmint::config::ImportExtension;
use specmint::plugin::{Plugin, PluginContext};
use specmint::testing::{PETSTORE, config, files, spec};
use specmint_plugin_client::ClientPlugin;

fn petstore(plugins: serde_json::Value) -> BTreeMap<String, String> {
    files(
        &[&ClientPlugin],
        &spec(PETSTORE),
        &config(json!({ "plugins": plugins })),
    )
}

#[test]
fn writes_one_file_per_operation_a_barrel_and_the_runtime() {
    let files = petstore(json!({ "ts": true, "client": true }));
    let names: Vec<&str> = files.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            ".specmint/auth.ts",
            ".specmint/client.ts",
            ".specmint/config.ts",
            ".specmint/mediaTypes.ts",
            ".specmint/serializers.ts",
            ".specmint/transport.ts",
            ".specmint/types.ts",
            "clients/addPet.ts",
            "clients/deletePet.ts",
            "clients/findPetsByStatus.ts",
            "clients/findPetsByTags.ts",
            "clients/getInventory.ts",
            "clients/getPetById.ts",
            "clients/getUserByName.ts",
            "clients/index.ts",
            "clients/loginUser.ts",
        ]
    );
}

#[test]
fn a_get_function_takes_the_operation_options_and_returns_its_typed_result() {
    let files = petstore(json!({ "ts": true, "client": true }));
    assert_eq!(
        files["clients/getPetById.ts"],
        "import type { Options, RequestResult, Unwrappable } from '../.specmint/client';
import type { GetPetByIdOptions, GetPetByIdResponses } from '../types';
import { client, resolveThrowOnError, withUnwrap } from '../.specmint/client';

export function getPetById<ThrowOnError extends boolean = true>(
  options: Options<GetPetByIdOptions, ThrowOnError>,
): Unwrappable<RequestResult<GetPetByIdResponses, ThrowOnError>> {
  const { client: apiClient = client, ...config } = options;

  return withUnwrap<RequestResult<GetPetByIdResponses, ThrowOnError>>(
    apiClient<GetPetByIdResponses, ThrowOnError>({
      method: 'GET',
      url: '/pet/{petId}',
      ...config,
      throwOnError: resolveThrowOnError(config.throwOnError, true),
    }),
  );
}
"
    );
}

#[test]
fn options_default_to_an_empty_object_only_when_no_parameter_is_required() {
    let files = petstore(json!({ "ts": true, "client": true }));
    assert!(
        files["clients/getInventory.ts"]
            .contains("  options: Options<GetInventoryOptions, ThrowOnError> = {},\n")
    );
    assert!(
        files["clients/loginUser.ts"]
            .contains("  options: Options<LoginUserOptions, ThrowOnError> = {},\n")
    );
    assert!(
        files["clients/getUserByName.ts"]
            .contains("  options: Options<GetUserByNameOptions, ThrowOnError>,\n")
    );
}

#[test]
fn a_parameter_style_the_spec_states_is_passed_to_the_runtime_and_a_call_can_override_it() {
    let files = petstore(json!({ "ts": true, "client": true }));
    assert!(
        files["clients/findPetsByTags.ts"].contains(
            "      ...config,\n      styles: { ...config.styles, query: { tags: { explode: true, allowReserved: true }, ...config.styles?.query } },\n"
        ),
        "{}",
        files["clients/findPetsByTags.ts"]
    );
    assert!(
        files["clients/findPetsByStatus.ts"].contains(
            "styles: { ...config.styles, query: { status: { explode: true }, ...config.styles?.query } },"
        )
    );
    assert!(!files["clients/loginUser.ts"].contains("styles"));
}

#[test]
fn path_and_header_styles_use_their_own_groups_and_quote_keys_that_are_not_identifiers() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /items/{item-id}:
    get:
      operationId: getItem
      parameters:
        - { name: item-id, in: path, required: true, style: label, explode: true, schema: { type: array, items: { type: string } } }
        - { name: X-Ids, in: header, explode: true, schema: { type: object } }
        - { name: filter, in: query, style: deepObject, schema: { type: object } }
      responses:
        "204": { description: none }
"##;
    let files = files(
        &[&ClientPlugin],
        &spec(yaml),
        &config(json!({ "plugins": { "ts": true, "client": true } })),
    );
    assert!(
        files["clients/getItem.ts"].contains(
            "styles: { ...config.styles, path: { 'item-id': { style: 'label', explode: true }, ...config.styles?.path }, query: { filter: { style: 'deepObject' }, ...config.styles?.query }, header: { 'X-Ids': { explode: true }, ...config.styles?.header } },"
        ),
        "{}",
        files["clients/getItem.ts"]
    );
}

#[test]
fn the_barrel_exports_every_function_and_the_runtime() {
    let files = petstore(json!({ "ts": true, "client": true }));
    assert_eq!(
        files["clients/index.ts"],
        "export { addPet } from './addPet';
export { deletePet } from './deletePet';
export { findPetsByStatus } from './findPetsByStatus';
export { findPetsByTags } from './findPetsByTags';
export { getInventory } from './getInventory';
export { getPetById } from './getPetById';
export { getUserByName } from './getUserByName';
export { loginUser } from './loginUser';
export { createClient, client, withUnwrap, unwrapResult, resolveThrowOnError, ResponseError, isResponseError, ValidationError, isValidationError, defaultTransport } from '../.specmint/client';
export type { MediaType, MediaTypeContext, MediaTypes, RequestBody, BodyEncoding, CookieParamStyle, HeaderParamStyle, PathParamStyle, PathStyle, QueryParamStyle, QueryStyle, Styles, HttpMethod, SuccessStatusCode, SuccessOf, ErrorOf, ToStatusNumber, EmptyErrorBody, DataOf, TypedHeaders, RequestResult, Unwrappable, Unwrapped, UnwrappedResult, DataShape, ContentType, OAuthFlowUrls, Auth, SecurityRequirement, AuthToken, AuthResolver, ResolvedRequest, Transport, ValidationIssue, StandardSchema, Validators, ValidationPart, RequestConfig, Options, ClientConfig, UrlConfig, ClientInstance, ResponseErrorOf, TransportOptions } from '../.specmint/client';
"
    );
}

#[test]
fn the_base_url_goes_into_the_config_file_written_for_the_spec() {
    let files = petstore(json!({ "ts": true, "client": true }));
    assert!(
        files[".specmint/config.ts"].ends_with("export const defaultConfig: ClientConfig = {};\n")
    );
    let files = petstore(
        json!({ "ts": true, "client": { "baseURL": "https://petstore3.swagger.io/api/v3" } }),
    );
    assert!(files[".specmint/config.ts"].ends_with(
        "export const defaultConfig: ClientConfig = {\n  baseURL: 'https://petstore3.swagger.io/api/v3',\n};\n"
    ));
}

#[test]
fn every_relative_import_carries_the_import_extension_and_resolves_from_a_nested_output() {
    let mut cfg = config(json!({
        "plugins": {
            "ts": { "output": { "path": "models/types.ts" } },
            "client": { "output": { "path": "api/clients" } }
        }
    }));
    cfg.output.extension.ts = ImportExtension::Ts;
    let files = files(&[&ClientPlugin], &spec(PETSTORE), &cfg);
    let operation = &files["api/clients/getPetById.ts"];
    assert!(
        operation.contains("from '../../.specmint/client.ts';"),
        "{operation}"
    );
    assert!(
        operation.contains("from '../../models/types.ts';"),
        "{operation}"
    );
    assert!(
        files["api/clients/index.ts"].contains("export { getPetById } from './getPetById.ts';")
    );
    assert!(
        files["api/clients/index.ts"]
            .contains("export { createClient, client, withUnwrap, unwrapResult, resolveThrowOnError, ResponseError, isResponseError, ValidationError, isValidationError, defaultTransport } from '../../.specmint/client.ts';")
    );
    let import = regex::Regex::new(r#"from '(\.[^']*)'"#).unwrap();
    for (name, contents) in files
        .iter()
        .filter(|(name, _)| name.starts_with(".specmint/"))
    {
        for found in import.captures_iter(contents) {
            assert!(found[1].ends_with(".ts"), "{name}: {}", &found[1]);
        }
    }
}

#[test]
fn function_names_follow_the_naming_rule_and_overrides() {
    let files = petstore(json!({
        "ts": true,
        "client": {
            "naming": { "suffix": "Request" },
            "overrides": [
                { "match": { "kind": "operationId", "pattern": "^getPetById$" }, "naming": { "prefix": "fetch", "suffix": "", "case": "PascalCase" } }
            ]
        }
    }));
    assert!(files.contains_key("clients/findPetsByStatusRequest.ts"));
    assert!(files["clients/fetchGetPetById.ts"].contains("export function fetchGetPetById<"));
}

#[test]
fn a_function_named_like_a_runtime_export_is_suffixed_so_the_barrel_keeps_both() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /client:
    get:
      operationId: client
      responses:
        "204": { description: none }
  /create:
    get:
      operationId: createClient
      responses:
        "204": { description: none }
"##;
    let files = files(
        &[&ClientPlugin],
        &spec(yaml),
        &config(json!({ "plugins": { "ts": true, "client": true } })),
    );
    assert!(files["clients/client_2.ts"].contains("export function client_2<"));
    assert!(files["clients/createClient_2.ts"].contains("export function createClient_2<"));
}

fn warnings(yaml: &str) -> Vec<String> {
    let parsed = spec(yaml);
    let cfg = config(json!({ "plugins": { "ts": true, "client": true } }));
    let naming = specmint::naming::Naming::new(cfg.naming.clone()).unwrap();
    let ctx = PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &parsed,
    };
    ClientPlugin.warnings(&ctx, &["ts", "client"]).unwrap()
}

#[test]
fn a_function_name_that_is_taken_or_not_allowed_is_suffixed() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    get: { operationId: index, responses: { "204": { description: none } } }
  /b:
    get: { operationId: get_thing, responses: { "204": { description: none } } }
  /c:
    get: { operationId: getThing, responses: { "204": { description: none } } }
  /d:
    get: { operationId: delete, responses: { "204": { description: none } } }
"##;
    let files = files(
        &[&ClientPlugin],
        &spec(yaml),
        &config(json!({ "plugins": { "ts": true, "client": true } })),
    );
    assert!(files["clients/index_2.ts"].contains("export function index_2<"));
    assert!(files["clients/getThing.ts"].contains("url: '/b'"));
    assert!(files["clients/getThing_2.ts"].contains("url: '/c'"));
    assert!(files["clients/_delete.ts"].contains("export function _delete<"));
    assert!(files["clients/index.ts"].contains("export { index_2 } from './index_2';"));
    assert_eq!(warnings(yaml), Vec::<String>::new());
}

#[test]
fn a_get_request_body_is_reported_and_keeps_the_options_required() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    get:
      operationId: search
      requestBody: { required: true, content: { application/json: { schema: { type: object } } } }
      parameters:
        - { name: q, in: query, content: { application/xml: { schema: { type: object } } } }
      responses: { "204": { description: none } }
"##;
    let files = files(
        &[&ClientPlugin],
        &spec(yaml),
        &config(json!({ "plugins": { "ts": true, "client": true } })),
    );
    assert!(
        files["clients/search.ts"].contains("  options: Options<SearchOptions, ThrowOnError>,\n")
    );
    assert_eq!(
        warnings(yaml),
        [
            "the client sends no body with a GET request, so the request body of search is not sent",
            "the client cannot encode application/xml, so the query parameter q of search is sent by its style instead",
        ]
    );
}

#[test]
fn a_base_url_with_an_expression_is_written_as_a_template_literal() {
    let files =
        petstore(json!({ "ts": true, "client": { "baseURL": "${process.env.API_URL}/`v1`" } }));
    assert!(
        files[".specmint/config.ts"].contains("  baseURL: `${process.env.API_URL}/\\`v1\\``,\n"),
        "{}",
        files[".specmint/config.ts"]
    );
}

#[test]
fn an_output_path_that_names_a_file_is_a_config_error() {
    let cfg = config(
        json!({ "plugins": { "ts": true, "client": { "output": { "path": "client.ts" } } } }),
    );
    let error = ClientPlugin.check_options(&cfg).unwrap_err().to_string();
    assert!(
        error.contains("plugins.client.output.path is a directory"),
        "{error}"
    );
}
