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
fn the_axios_transport_writes_the_same_files_and_functions_with_only_its_transport_and_the_barrel_differing()
 {
    let fetch = generate(PETSTORE, json!({ "ts": true, "client": true }));
    let axios = generate(
        PETSTORE,
        json!({ "ts": true, "client": { "transport": "axios" } }),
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
    assert_eq!(differing, [".specmint/transport.ts", "clients/index.ts"]);
    assert_eq!(
        axios["clients/index.ts"].replace("createAxiosTransport, getAxiosInstance, ", ""),
        fetch["clients/index.ts"]
    );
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
fn the_fetch_transport_is_the_default() {
    assert_eq!(
        generate(
            PETSTORE,
            json!({ "ts": true, "client": { "transport": "fetch" } })
        ),
        generate(PETSTORE, json!({ "ts": true, "client": true }))
    );
}

#[test]
fn an_unknown_transport_is_a_config_error() {
    let error = config_error(json!({ "transport": "ky" }));
    assert!(error.contains("unknown variant `ky`"), "{error}");
}

#[test]
fn the_axios_transport_exports_are_reserved_in_the_barrel() {
    let axios = generate(
        EDGES,
        json!({ "ts": true, "client": { "transport": "axios" } }),
    );
    assert!(axios.contains_key("clients/createAxiosTransport_2.ts"));
    let fetch = generate(EDGES, json!({ "ts": true, "client": true }));
    assert!(fetch.contains_key("clients/createAxiosTransport.ts"));
}

#[test]
fn the_axios_transport_reports_what_it_cannot_send_by_its_own_name() {
    assert_eq!(
        warnings(EDGES, json!({ "transport": "axios" })),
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
    let barrel = &files["clients/index.ts"];
    assert!(
        barrel.contains("export { getPetById } from './getPetById';\n"),
        "{barrel}"
    );
    assert!(!barrel.contains("../../client"), "{barrel}");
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
    assert!(!files["clients/index.ts"].contains("@app/client"));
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
fn an_import_path_lists_no_runtime_file_as_its_output() {
    let cfg = config(json!({ "plugins": { "ts": true, "client": { "importPath": "../client" } } }));
    assert!(ClientPlugin.output_files(&cfg).unwrap().is_empty());
}

#[test]
fn an_import_path_reserves_only_the_names_a_function_imports_from_it() {
    let yaml = r#"
openapi: 3.1.0
info: { title: t, version: "1" }
paths:
  /a:
    get:
      operationId: createClient
      responses: { "204": { description: none } }
  /b:
    get:
      operationId: withUnwrap
      responses: { "204": { description: none } }
"#;
    let custom = generate(
        yaml,
        json!({ "ts": true, "client": { "importPath": "../client" } }),
    );
    assert!(custom.contains_key("clients/createClient.ts"));
    assert!(custom.contains_key("clients/withUnwrap_2.ts"));
    let bundled = generate(yaml, json!({ "ts": true, "client": true }));
    assert!(bundled.contains_key("clients/createClient_2.ts"));
}

#[test]
fn options_the_bundled_runtime_takes_are_config_errors_with_an_import_path() {
    let error = config_error(json!({ "importPath": "../client", "transport": "axios" }));
    assert!(
        error.contains("plugins.client.transport picks how the bundled runtime sends requests, and plugins.client.importPath replaces that runtime with your own; remove one of them"),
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

#[test]
fn an_import_path_reserves_what_each_return_type_and_validator_imports() {
    let yaml = r#"
openapi: 3.1.0
info: { title: t, version: "1" }
paths:
  /a:
    get:
      operationId: withUnwrap
      responses: { "204": { description: none } }
  /b:
    get:
      operationId: unwrapResult
      responses: { "204": { description: none } }
"#;
    for (return_type, with_unwrap, unwrap_result) in [
        ("full", "withUnwrap_2", "unwrapResult"),
        ("data", "withUnwrap", "unwrapResult_2"),
        ("plain", "withUnwrap", "unwrapResult"),
    ] {
        let files = generate(
            yaml,
            json!({ "ts": true, "client": { "importPath": "../client", "returnType": return_type } }),
        );
        for name in [with_unwrap, unwrap_result] {
            assert!(
                files.contains_key(&format!("clients/{name}.ts")),
                "{return_type} {name}: {:?}",
                files.keys()
            );
        }
    }
}

#[test]
fn a_picked_server_no_plugin_uses_is_reported_with_an_import_path() {
    let mut parsed = spec(PETSTORE);
    parsed.base_url = Some("https://api.test".into());
    let run_with = |client: serde_json::Value, msw: serde_json::Value, selected: &[&str]| {
        let cfg = config(json!({ "plugins": { "ts": true, "client": client, "msw": msw } }));
        let naming = specmint::naming::Naming::new(cfg.naming.clone()).unwrap();
        let ctx = PluginContext {
            config: &cfg,
            naming: &naming,
            spec: &parsed,
        };
        ClientPlugin.warnings(&ctx, selected).unwrap()
    };
    let run = |client, selected: &[&str]| run_with(client, json!(true), selected);
    let custom = json!({ "importPath": "../client" });
    let unused = [
        "adapter.server picks https://api.test, which nothing uses, because plugins.client.importPath replaces the runtime it is written into; set the base URL in ../client instead",
    ];
    assert_eq!(run(custom.clone(), &["ts", "client"]), unused);
    let everything = ["ts", "client", "msw"];
    let own_url = json!({ "baseURL": "http://localhost" });
    assert_eq!(run_with(custom.clone(), own_url, &everything), unused);
    let any_url = json!({ "baseURL": "*" });
    assert!(run_with(custom.clone(), any_url, &everything).is_empty());
    assert!(run(custom, &["ts", "client", "msw"]).is_empty());
    assert!(run(json!(true), &["ts", "client"]).is_empty());
}
