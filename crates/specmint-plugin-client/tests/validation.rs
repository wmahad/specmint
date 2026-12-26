use std::collections::BTreeMap;

use serde_json::json;
use specmint::config::ImportExtension;
use specmint::plugin::Plugin;
use specmint::testing::{config, files, spec};
use specmint_plugin_client::ClientPlugin;
use specmint_plugin_zod::ZodPlugin;

const SPEC: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets/{petId}:
    put:
      operationId: updatePet
      parameters:
        - { name: petId, in: path, required: true, schema: { type: integer } }
        - { name: dryRun, in: query, schema: { type: boolean } }
      requestBody:
        required: true
        content:
          application/json: { schema: { $ref: "#/components/schemas/Pet" } }
          multipart/form-data:
            schema: { type: object, properties: { photo: { type: string, format: binary } } }
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { $ref: "#/components/schemas/Pet" } } }
        "4XX":
          description: bad
          content: { application/json: { schema: { $ref: "#/components/schemas/Problem" } } }
  /pets:
    post:
      operationId: addPet
      requestBody:
        content:
          application/json: { schema: { $ref: "#/components/schemas/Pet" } }
      responses: { "204": { description: made } }
components:
  schemas:
    Pet:
      type: object
      required: [name]
      properties:
        name: { type: string }
        secret: { type: string, writeOnly: true }
    Problem:
      type: object
      required: [message]
      properties: { message: { type: string } }
"##;

fn generate(client: serde_json::Value) -> BTreeMap<String, String> {
    files(
        &[&ClientPlugin, &ZodPlugin],
        &spec(SPEC),
        &config(json!({ "plugins": { "ts": true, "zod": true, "client": client } })),
    )
}

#[test]
fn without_a_validator_nothing_is_validated() {
    let files = generate(json!(true));
    assert!(!files["clients/updatePet.ts"].contains("validators"));
    assert!(!files["clients/updatePet.ts"].contains("../zod"));
}

#[test]
fn validator_zod_passes_every_part_s_operation_schemas() {
    let files = generate(json!({ "validator": "zod" }));
    assert_eq!(
        files["clients/updatePet.ts"],
        "import type { Options, RequestResult, Unwrappable, ValidationError } from '../.specmint/client';
import type { UpdatePetOptions, UpdatePetResponses } from '../types';
import { updatePetBodyFormDataSchema, updatePetBodyJsonSchema, updatePetPathSchema, updatePetQuerySchema, updatePetStatus200Schema, updatePetStatus4xxSchema } from '../zod';
import { client, resolveThrowOnError, withUnwrap } from '../.specmint/client';

export function updatePet<ThrowOnError extends boolean = true>(
  options: Options<UpdatePetOptions, ThrowOnError>,
): Unwrappable<RequestResult<UpdatePetResponses, ThrowOnError, Record<never, never>, ValidationError>> {
  const { client: apiClient = client, ...config } = options;

  return withUnwrap<RequestResult<UpdatePetResponses, ThrowOnError, Record<never, never>, ValidationError>>(
    apiClient<UpdatePetResponses, ThrowOnError, Record<never, never>, ValidationError>({
      method: 'PUT',
      url: '/pets/{petId}',
      ...config,
      contentType: config.contentType ?? { request: 'application/json' },
      validators: { body: { 'application/json': updatePetBodyJsonSchema, 'multipart/form-data': updatePetBodyFormDataSchema }, bodyRequired: true, path: updatePetPathSchema, query: updatePetQuerySchema, responses: { '200': updatePetStatus200Schema, '4xx': updatePetStatus4xxSchema }, ...config.validators },
      throwOnError: resolveThrowOnError(config.throwOnError, true),
    }),
  );
}
"
    );
}

#[test]
fn a_single_content_type_body_passes_its_body_schema() {
    let files = generate(json!({ "validator": "zod" }));
    assert!(
        files["clients/addPet.ts"].contains(
            "validators: { body: addPetBodySchema, responses: { '204': addPetStatus204Schema }, ...config.validators },"
        ),
        "{}",
        files["clients/addPet.ts"]
    );
}

#[test]
fn each_part_can_be_switched_on_alone() {
    let request = generate(json!({ "validator": { "request": "zod" } }));
    let file = &request["clients/updatePet.ts"];
    assert!(file.contains("validators: { body: {"), "{file}");
    assert!(!file.contains("path: updatePetPathSchema"), "{file}");
    assert!(!file.contains("responses:"), "{file}");
    assert!(!file.contains("ValidationError"), "{file}");

    let params = generate(json!({ "validator": { "params": "zod" } }));
    let file = &params["clients/updatePet.ts"];
    assert!(
        file.contains(
            "validators: { path: updatePetPathSchema, query: updatePetQuerySchema, ...config.validators },"
        ),
        "{file}"
    );

    let response = generate(json!({ "validator": { "response": "zod", "params": false } }));
    let file = &response["clients/updatePet.ts"];
    assert!(
        file.contains(
            "validators: { responses: { '200': updatePetStatus200Schema, '4xx': updatePetStatus4xxSchema }, ...config.validators },"
        ),
        "{file}"
    );
    assert!(file.contains("ValidationError"), "{file}");
}

#[test]
fn validator_false_validates_nothing() {
    let files = generate(json!({ "validator": false }));
    assert!(!files["clients/updatePet.ts"].contains("validators"));
}

#[test]
fn an_unknown_validator_is_a_config_error() {
    let cfg = config(
        json!({ "plugins": { "ts": true, "zod": true, "client": { "validator": "valibot" } } }),
    );
    let err = ClientPlugin.check_options(&cfg).unwrap_err().to_string();
    assert!(err.contains("validator"), "{err}");
}

#[test]
fn the_validator_needs_the_zod_plugin() {
    let cfg = config(json!({ "plugins": { "ts": true, "client": { "validator": "zod" } } }));
    let names: Vec<&str> = ClientPlugin
        .active_dependencies(&cfg)
        .unwrap()
        .iter()
        .map(|dependency| dependency.plugin)
        .collect();
    assert_eq!(names, ["ts", "zod"]);
    let off = config(
        json!({ "plugins": { "ts": true, "client": { "validator": { "request": false } } } }),
    );
    let names: Vec<&str> = ClientPlugin
        .active_dependencies(&off)
        .unwrap()
        .iter()
        .map(|dependency| dependency.plugin)
        .collect();
    assert_eq!(names, ["ts"]);
}

#[test]
fn imports_take_the_import_extension_and_the_zod_output_path() {
    let mut cfg = config(json!({
        "plugins": { "ts": true, "zod": { "output": { "path": "schemas/zod.ts" } }, "client": { "validator": "zod" } }
    }));
    cfg.output.extension.ts = ImportExtension::Js;
    let files = files(&[&ClientPlugin, &ZodPlugin], &spec(SPEC), &cfg);
    assert!(
        files["clients/addPet.ts"].contains("from '../schemas/zod.js';"),
        "{}",
        files["clients/addPet.ts"]
    );
}

#[test]
fn a_required_write_only_property_in_a_validated_response_is_a_warning() {
    let spec = spec(SPEC);
    let cfg = config(
        json!({ "plugins": { "ts": true, "zod": true, "client": { "validator": { "response": "zod" } } } }),
    );
    let naming = specmint::plugin::naming_for([&ClientPlugin as &dyn Plugin], &cfg, &spec).unwrap();
    let ctx = specmint::plugin::PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &spec,
    };
    let warnings = ClientPlugin.warnings(&ctx, &[]).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");

    let required = SPEC.replace("required: [name]", "required: [name, secret]");
    let spec = specmint::testing::spec(&required);
    let ctx = specmint::plugin::PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &spec,
    };
    let warnings = ClientPlugin.warnings(&ctx, &[]).unwrap();
    assert_eq!(
        warnings,
        [
            "Pet requires its writeOnly property secret, which a response leaves out, so the client rejects a valid response of updatePet when it validates it through zod.ts"
        ]
    );
}

#[test]
fn a_required_read_only_property_kept_by_recursion_is_a_warning() {
    let recursive = SPEC.replace(
        "        secret: { type: string, writeOnly: true }",
        "        id: { type: integer, readOnly: true }\n        children: { type: array, items: { $ref: \"#/components/schemas/Pet\" } }",
    );
    let spec = spec(&recursive.replace("required: [name]", "required: [name, id]"));
    let cfg = config(
        json!({ "plugins": { "ts": true, "zod": true, "client": { "validator": { "request": "zod" } } } }),
    );
    let naming = specmint::plugin::naming_for([&ClientPlugin as &dyn Plugin], &cfg, &spec).unwrap();
    let ctx = specmint::plugin::PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &spec,
    };
    assert_eq!(
        ClientPlugin.warnings(&ctx, &[]).unwrap(),
        ["updatePet", "addPet"].map(|id| format!(
            "Pet requires its readOnly property id, and the request body of {id} is recursive through Pet, so the client rejects a valid nested value when it validates it through zod.ts"
        ))
    );
}
