use std::collections::BTreeMap;

use serde_json::json;
use specmint::config::ImportExtension;
use specmint::plugin::{Plugin, PluginContext};
use specmint::testing::{PETSTORE, config, files, spec};
use specmint_plugin_client::ClientPlugin;

fn generate(yaml: &str, plugins: serde_json::Value) -> BTreeMap<String, String> {
    files(
        &[&ClientPlugin],
        &spec(yaml),
        &config(json!({ "plugins": plugins })),
    )
}

fn warnings(yaml: &str, client: serde_json::Value) -> Vec<String> {
    let parsed = spec(yaml);
    let cfg = config(json!({ "plugins": { "ts": true, "client": client } }));
    let naming = specmint::naming::Naming::new(cfg.naming.clone()).unwrap();
    let ctx = PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &parsed,
    };
    ClientPlugin.warnings(&ctx, &["ts", "client"]).unwrap()
}

fn config_error(client: serde_json::Value) -> String {
    let cfg = config(json!({ "plugins": { "ts": true, "client": client } }));
    ClientPlugin.check_options(&cfg).unwrap_err().to_string()
}

const EDGES: &str = r##"
openapi: 3.1.0
info: { title: t, version: "1" }
paths:
  /tls:
    get:
      operationId: getTls
      security: [{ tls: [] }]
      responses: { "204": { description: none } }
  /trace:
    trace:
      operationId: traceIt
      responses: { "204": { description: none } }
  /search:
    get:
      operationId: search
      requestBody: { content: { application/json: { schema: { type: object } } } }
      responses: { "204": { description: none } }
  /upload:
    post:
      operationId: upload
      requestBody: { content: { application/vnd.custom: { schema: { type: object } } } }
      responses: { "204": { description: none } }
  /create:
    get:
      operationId: createAxiosTransport
      responses: { "204": { description: none } }
components:
  securitySchemes:
    tls: { type: mutualTLS }
"##;

#[test]
fn the_axios_client_writes_the_same_files_and_functions_with_only_its_transport_differing() {
    let fetch = generate(PETSTORE, json!({ "ts": true, "client": true }));
    let axios = generate(
        PETSTORE,
        json!({ "ts": true, "client": { "client": "axios" } }),
    );
    assert_eq!(
        fetch.keys().collect::<Vec<_>>(),
        axios.keys().collect::<Vec<_>>()
    );
    let differing: Vec<&str> = fetch
        .iter()
        .filter(|(name, contents)| axios[*name] != **contents)
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(differing, [".specmint/transport.ts"]);
    let transport = &axios[".specmint/transport.ts"];
    assert!(
        transport.starts_with("import axios from 'axios';\n"),
        "{transport}"
    );
    assert!(transport.contains("export type TransportOptions = AxiosRequestConfig;"));
    assert!(transport.contains("export function createAxiosTransport("));
    assert!(transport.contains("export function getAxiosInstance("));
    assert!(transport.contains("export const defaultTransport: Transport ="));
    assert!(
        fetch[".specmint/transport.ts"].contains("export type TransportOptions = RequestInit;")
    );
    assert!(!fetch[".specmint/transport.ts"].contains("axios"));
}

#[test]
fn client_fetch_is_the_default() {
    assert_eq!(
        generate(
            PETSTORE,
            json!({ "ts": true, "client": { "client": "fetch" } })
        ),
        generate(PETSTORE, json!({ "ts": true, "client": true }))
    );
}

#[test]
fn an_unknown_http_client_is_a_config_error() {
    let error = config_error(json!({ "client": "ky" }));
    assert!(error.contains("unknown variant `ky`"), "{error}");
}

#[test]
fn the_axios_transport_exports_are_reserved_in_the_barrel() {
    let axios = generate(
        EDGES,
        json!({ "ts": true, "client": { "client": "axios" } }),
    );
    assert!(axios.contains_key("clients/createAxiosTransport_2.ts"));
    let fetch = generate(EDGES, json!({ "ts": true, "client": true }));
    assert!(fetch.contains_key("clients/createAxiosTransport.ts"));
}

#[test]
fn the_axios_client_reports_what_it_cannot_send_by_its_own_name() {
    assert_eq!(
        warnings(EDGES, json!({ "client": "axios" })),
        [
            "a web Request cannot carry TRACE, so the client writes no function for traceIt",
            "axios presents a client certificate only through an httpsAgent in options, so the transport must supply the mutualTLS scheme tls of getTls",
            "the client sends no body with a GET request, so the request body of search is not sent",
            "the client has no encoder for application/vnd.custom, so upload sends that body only when it is already encoded, such as a string or Blob, or when mediaTypes['application/vnd.custom'].encode is set",
        ]
    );
}

#[test]
fn an_import_path_writes_no_runtime_and_functions_import_from_it_as_given() {
    let files = generate(
        PETSTORE,
        json!({ "ts": true, "client": { "importPath": "../../client" } }),
    );
    assert!(
        files.keys().all(|name| !name.starts_with(".specmint/")),
        "{:?}",
        files.keys()
    );
    assert_eq!(
        files["clients/getPetById.ts"],
        "import type { Options, RequestResult, Unwrappable } from '../../client';
import type { GetPetByIdOptions, GetPetByIdResponses } from '../types';
import { client, resolveThrowOnError, withUnwrap } from '../../client';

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
    assert!(
        files["clients/index.ts"].ends_with(
            "export { getUserByName } from './getUserByName';\nexport * from '../../client';\n"
        ),
        "{}",
        files["clients/index.ts"]
    );
}

#[test]
fn an_import_path_is_written_as_given_whatever_the_import_extension() {
    let mut cfg = config(json!({
        "plugins": { "ts": true, "client": { "importPath": "@app/client", "returnType": "data" } }
    }));
    cfg.output.extension.ts = ImportExtension::Ts;
    let files = files(&[&ClientPlugin], &spec(PETSTORE), &cfg);
    assert!(files["clients/getInventory.ts"].starts_with(
        "import type { Options, UnwrappedResult } from '@app/client';\nimport type { GetInventoryOptions, GetInventoryResponses } from '../types.ts';\nimport { client, resolveThrowOnError, unwrapResult } from '@app/client';\n"
    ), "{}", files["clients/getInventory.ts"]);
    assert!(files["clients/index.ts"].ends_with("export * from '@app/client';\n"));
}

#[test]
fn an_import_path_with_response_validation_imports_validation_error_from_it() {
    let files = files(
        &[&ClientPlugin, &specmint_plugin_zod::ZodPlugin],
        &spec(PETSTORE),
        &config(
            json!({ "plugins": { "ts": true, "zod": true, "client": { "importPath": "../client", "validator": "zod" } } }),
        ),
    );
    assert!(
        files["clients/getInventory.ts"].starts_with(
            "import type { Options, RequestResult, Unwrappable, ValidationError } from '../client';\n"
        ),
        "{}",
        files["clients/getInventory.ts"]
    );
    assert!(files["clients/getInventory.ts"].contains(
        "validators: { responses: { '200': getInventoryStatus200Schema }, ...config.validators },"
    ));
}

#[test]
fn an_import_path_lists_only_the_barrel_as_its_output() {
    let cfg = config(json!({ "plugins": { "ts": true, "client": { "importPath": "../client" } } }));
    let outputs: Vec<String> = ClientPlugin
        .output_files(&cfg)
        .unwrap()
        .into_iter()
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .collect();
    assert_eq!(outputs, ["clients/index.ts"]);
}

#[test]
fn options_the_bundled_runtime_takes_are_config_errors_with_an_import_path() {
    let error = config_error(json!({ "importPath": "../client", "client": "axios" }));
    assert!(
        error.contains("plugins.client.client picks the bundled runtime's HTTP client, and plugins.client.importPath replaces that runtime with your own; remove one of them"),
        "{error}"
    );
    let error = config_error(json!({ "importPath": "../client", "baseURL": "https://api.test" }));
    assert!(
        error.contains("plugins.client.baseURL is written into the bundled runtime, which plugins.client.importPath replaces; set the base URL in your client module instead"),
        "{error}"
    );
    let error = config_error(json!({ "importPath": " " }));
    assert!(
        error.contains("plugins.client.importPath is empty; name your client module, or leave importPath out to write the bundled runtime"),
        "{error}"
    );
}

#[test]
fn an_import_path_reports_only_what_the_generated_functions_leave_out() {
    assert_eq!(
        warnings(EDGES, json!({ "importPath": "../client" })),
        [
            "the client writes no function for the TRACE operation traceIt",
            "the generated functions pass no mutualTLS scheme, so your client must supply the mutualTLS scheme tls of getTls",
        ]
    );
}
