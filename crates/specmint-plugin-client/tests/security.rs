use std::collections::BTreeMap;

use serde_json::json;
use specmint::plugin::{Plugin, PluginContext};
use specmint::testing::{PETSTORE, config, files, spec};
use specmint_plugin_client::ClientPlugin;

const SECURE: &str = r##"
openapi: 3.1.0
info: { title: secure, version: "1" }
servers: [{ url: https://global.example.com }]
security: [{ key_header: [] }]
paths:
  /items:
    get:
      operationId: listItems
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { type: array, items: { type: string } } } }
        "401":
          description: no
          content: { application/json: { schema: { type: object, properties: { reason: { type: string } } } } }
    post:
      operationId: createItem
      security: [{ bearer: [] }, { basic: [], key_query: [] }, {}]
      responses: { "201": { description: made } }
  /public:
    get:
      operationId: getPublic
      security: []
      responses: { "200": { description: ok } }
  /oauth:
    get:
      operationId: getOauth
      security: [{ oauth: [read] }, { oidc: [] }]
      responses: { "200": { description: ok } }
  /tls:
    get:
      operationId: getTls
      security: [{ tls: [], key_cookie: [] }, { tls: [] }, { missing: [] }]
      responses: { "200": { description: ok } }
  /regional:
    servers:
      - url: "https://{region}.example.com/v2"
        variables: { region: { default: eu } }
    get:
      operationId: getRegional
      responses: { "200": { description: ok } }
    put:
      operationId: putRegional
      servers: [{ url: /v3 }]
      responses: { "200": { description: ok } }
components:
  securitySchemes:
    key_header: { type: apiKey, in: header, name: X-API-Key }
    key_query: { type: apiKey, in: query, name: api_key }
    key_cookie: { type: apiKey, in: cookie, name: session }
    bearer: { type: http, scheme: bearer }
    basic: { type: http, scheme: basic }
    oauth:
      type: oauth2
      flows: { clientCredentials: { tokenUrl: https://auth.example.com/token, scopes: { read: r } } }
    oidc: { type: openIdConnect, openIdConnectUrl: https://auth.example.com/oidc }
    tls: { type: mutualTLS }
"##;

fn generate(client: serde_json::Value) -> BTreeMap<String, String> {
    files(
        &[&ClientPlugin],
        &spec(SECURE),
        &config(json!({ "plugins": { "ts": true, "client": client } })),
    )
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
fn each_requirement_is_passed_to_the_runtime_with_its_schemes() {
    let files = generate(json!(true));
    assert!(
        files["clients/createItem.ts"].contains(
            "      url: '/items',\n      ...config,\n      security: config.security ?? [[{ type: 'http', id: 'bearer', scheme: 'bearer' }], [{ type: 'http', id: 'basic', scheme: 'basic' }, { type: 'apiKey', id: 'key_query', name: 'api_key', in: 'query' }]],\n"
        ),
        "{}",
        files["clients/createItem.ts"]
    );
    assert!(files["clients/listItems.ts"].contains(
        "      security: config.security ?? [[{ type: 'apiKey', id: 'key_header', name: 'X-API-Key', in: 'header' }]],\n"
    ));
    assert!(!files["clients/getPublic.ts"].contains("security"));
}

#[test]
fn oauth2_and_openid_connect_schemes_carry_their_scopes_and_urls_to_the_auth_hook() {
    let files = generate(json!(true));
    assert!(
        files["clients/getOauth.ts"].contains(
            "      security: config.security ?? [[{ type: 'oauth2', id: 'oauth', scopes: ['read'], flows: { clientCredentials: { tokenUrl: 'https://auth.example.com/token' } } }], [{ type: 'openIdConnect', id: 'oidc', url: 'https://auth.example.com/oidc' }]],\n"
        ),
        "{}",
        files["clients/getOauth.ts"]
    );
}

#[test]
fn mutual_tls_and_undeclared_schemes_are_left_out_and_mutual_tls_is_reported() {
    let files = generate(json!(true));
    assert!(
        files["clients/getTls.ts"].contains(
            "      security: config.security ?? [[{ type: 'apiKey', id: 'key_cookie', name: 'session', in: 'cookie' }]],\n"
        ),
        "{}",
        files["clients/getTls.ts"]
    );
    assert_eq!(
        warnings(SECURE),
        [
            "fetch cannot present a client certificate, so the transport must supply the mutualTLS scheme tls of getTls",
        ]
    );
}

#[test]
fn an_operation_or_path_server_is_the_default_base_url_of_its_calls() {
    let files = generate(json!({ "baseURL": "https://configured.example.com" }));
    assert!(
        files["clients/getRegional.ts"].contains(
            "      url: '/regional',\n      serverURL: 'https://eu.example.com/v2',\n      ...config,\n      security: config.security ?? ["
        ),
        "{}",
        files["clients/getRegional.ts"]
    );
    assert!(files["clients/putRegional.ts"].contains("      serverURL: '/v3',\n"));
    assert!(!files["clients/listItems.ts"].contains("serverURL"));
}

#[test]
fn throw_on_error_default_sets_the_generated_default_and_its_type() {
    let files = generate(json!({ "throwOnErrorDefault": false }));
    let list = &files["clients/listItems.ts"];
    assert!(list.contains("export function listItems<ThrowOnError extends boolean = false>(\n"));
    assert!(
        list.contains("      throwOnError: resolveThrowOnError(config.throwOnError, false),\n")
    );
}

#[test]
fn return_type_data_resolves_to_the_body_unless_the_call_does_not_throw() {
    let files = generate(json!({ "returnType": "data" }));
    assert_eq!(
        files["clients/getPublic.ts"],
        "import type { Options, UnwrappedResult } from '../.specmint/client';
import type { GetPublicOptions, GetPublicResponses } from '../types';
import { client, resolveThrowOnError, unwrapResult } from '../.specmint/client';

export function getPublic<ThrowOnError extends boolean = true>(
  options: Options<GetPublicOptions, ThrowOnError> = {},
): Promise<UnwrappedResult<GetPublicResponses, ThrowOnError>> {
  const { client: apiClient = client, ...config } = options;
  const throwOnError = resolveThrowOnError(config.throwOnError, true);

  return unwrapResult(
    apiClient<GetPublicResponses, ThrowOnError>({
      method: 'GET',
      url: '/public',
      ...config,
      throwOnError,
    }),
    throwOnError,
  );
}
"
    );
}

#[test]
fn return_type_plain_resolves_to_the_full_result_without_unwrap() {
    let files = generate(json!({ "returnType": "plain" }));
    assert_eq!(
        files["clients/getPublic.ts"],
        "import type { Options, RequestResult } from '../.specmint/client';
import type { GetPublicOptions, GetPublicResponses } from '../types';
import { client, resolveThrowOnError } from '../.specmint/client';

export function getPublic<ThrowOnError extends boolean = true>(
  options: Options<GetPublicOptions, ThrowOnError> = {},
): Promise<RequestResult<GetPublicResponses, ThrowOnError>> {
  const { client: apiClient = client, ...config } = options;

  return apiClient<GetPublicResponses, ThrowOnError>({
    method: 'GET',
    url: '/public',
    ...config,
    throwOnError: resolveThrowOnError(config.throwOnError, true),
  });
}
"
    );
}

#[test]
fn an_unknown_return_type_is_a_config_error() {
    let cfg = config(json!({ "plugins": { "ts": true, "client": { "returnType": "body" } } }));
    let error = ClientPlugin.check_options(&cfg).unwrap_err().to_string();
    assert!(error.contains("body"), "{error}");
}

#[test]
fn the_auth_runtime_is_written_with_the_client() {
    let files = files(
        &[&ClientPlugin],
        &spec(PETSTORE),
        &config(json!({ "plugins": { "ts": true, "client": true } })),
    );
    assert!(files.contains_key(".specmint/auth.ts"));
    assert!(files[".specmint/client.ts"].contains("from './auth';"));
}

#[test]
fn a_backslash_in_a_base_url_expression_stays_a_backslash() {
    let files = generate(json!({ "baseURL": "${process.env.API_URL}\\v1" }));
    assert!(
        files[".specmint/config.ts"].contains("  baseURL: `${process.env.API_URL}\\\\v1`,\n"),
        "{}",
        files[".specmint/config.ts"]
    );
}

#[test]
fn schemes_of_one_requirement_that_share_a_slot_are_reported() {
    let yaml = r##"
openapi: 3.0.3
info: { title: clash, version: "1" }
paths:
  /a:
    get:
      operationId: getA
      security:
        - { bearer: [], basic: [] }
        - { query_one: [], query_two: [] }
        - { cookie_one: [], cookie_two: [] }
        - { upper: [], lower: [] }
        - { raw: [], bearer: [] }
        - { bearer: [], basic: [] }
        - { query_one: [], cookie_one: [], upper: [] }
      responses: { "200": { description: ok } }
components:
  securitySchemes:
    bearer: { type: http, scheme: bearer }
    basic: { type: http, scheme: basic }
    raw: { type: apiKey, in: header, name: Authorization }
    query_one: { type: apiKey, in: query, name: key }
    query_two: { type: apiKey, in: query, name: key }
    cookie_one: { type: apiKey, in: cookie, name: key }
    cookie_two: { type: apiKey, in: cookie, name: key }
    upper: { type: apiKey, in: header, name: X-Key }
    lower: { type: apiKey, in: header, name: x-key }
"##;
    let clash = |second: &str, first: &str, slot: &str| {
        format!(
            "getA requires the security schemes {first} and {second} together, but both go in the {slot}, so the client sends only {first} there (at paths[\"/a\"].get)"
        )
    };
    assert_eq!(
        warnings(yaml),
        [
            clash("basic", "bearer", "authorization header"),
            clash("query_two", "query_one", "key query parameter"),
            clash("cookie_two", "cookie_one", "key cookie"),
            clash("lower", "upper", "x-key header"),
            clash("bearer", "raw", "authorization header"),
        ]
    );
}

#[test]
fn declared_response_headers_type_the_result_headers_by_status() {
    let yaml = r##"
openapi: 3.0.3
info: { title: headers, version: "1" }
paths:
  /a:
    get:
      operationId: getA
      responses:
        "200": { description: ok, headers: { X-Total: { schema: { type: integer } } } }
        "204": { description: none }
        default: { description: no, headers: { X-Trace: { schema: { type: string } } } }
"##;
    let files = files(
        &[&ClientPlugin],
        &spec(yaml),
        &config(json!({ "plugins": { "ts": true, "client": true } })),
    );
    let get = &files["clients/getA.ts"];
    assert!(
        get.contains(
            "import type { GetAOptions, GetAResponses, GetAStatus200Headers, GetAStatusDefaultHeaders } from '../types';"
        ),
        "{get}"
    );
    assert!(
        get.contains(
            "RequestResult<GetAResponses, ThrowOnError, { '200': GetAStatus200Headers; default: GetAStatusDefaultHeaders }>"
        ),
        "{get}"
    );
}
