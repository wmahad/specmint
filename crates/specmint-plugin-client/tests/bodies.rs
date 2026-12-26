use std::collections::BTreeMap;

use serde_json::json;
use specmint::plugin::{Plugin, PluginContext};
use specmint::testing::{PETSTORE, config, files, spec};
use specmint_plugin_client::ClientPlugin;

const BODIES: &str = r##"
openapi: 3.0.3
info: { title: bodies, version: "1" }
paths:
  /things:
    post:
      operationId: createThing
      requestBody:
        required: true
        content:
          application/json: { schema: { $ref: "#/components/schemas/Thing" } }
      responses: { "201": { description: made } }
  /things/{id}:
    patch:
      operationId: patchThing
      parameters:
        - { name: id, in: path, required: true, schema: { type: integer } }
      requestBody:
        content:
          application/merge-patch+json: { schema: { $ref: "#/components/schemas/Thing" } }
      responses: { "204": { description: none } }
    delete:
      operationId: deleteThing
      parameters:
        - { name: id, in: path, required: true, schema: { type: integer } }
      responses: { "204": { description: none } }
    head:
      operationId: headThing
      parameters:
        - { name: id, in: path, required: true, schema: { type: integer } }
      responses: { "200": { description: ok } }
    options:
      operationId: thingOptions
      parameters:
        - { name: id, in: path, required: true, schema: { type: integer } }
      responses: { "204": { description: none } }
    trace:
      operationId: traceThing
      parameters:
        - { name: id, in: path, required: true, schema: { type: integer } }
      responses: { "200": { description: ok } }
  /search:
    post:
      operationId: search
      requestBody:
        required: true
        content:
          application/x-www-form-urlencoded:
            schema:
              type: object
              properties:
                ids: { type: array, items: { type: integer } }
                tags: { type: array, items: { type: string } }
                filter: { type: object, additionalProperties: { type: string } }
                meta: { type: object, additionalProperties: true }
                q: { type: string }
            encoding:
              ids: { style: form, explode: false }
              filter: { style: deepObject, explode: true }
              meta: { contentType: application/json }
      responses: { "200": { description: ok } }
  /upload:
    put:
      operationId: upload
      requestBody:
        required: true
        content:
          multipart/form-data:
            schema:
              type: object
              required: [file]
              properties:
                file: { type: string, format: binary }
                tags: { type: array, items: { type: string } }
                meta: { type: object, properties: { a: { type: integer } } }
            encoding:
              meta: { contentType: application/json }
      responses: { "204": { description: none } }
  /raw:
    put:
      operationId: putRaw
      requestBody:
        required: true
        content:
          application/octet-stream: { schema: { type: string, format: binary } }
      responses: { "204": { description: none } }
  /raw-any:
    put:
      operationId: putRawAny
      requestBody:
        content:
          image/png: {}
      responses: { "204": { description: none } }
  /text:
    post:
      operationId: postText
      requestBody:
        required: true
        content:
          text/plain: { schema: { type: string } }
      responses: { "204": { description: none } }
  /pick:
    post:
      operationId: pick
      requestBody:
        required: true
        content:
          multipart/form-data:
            schema: { type: object, required: [file], properties: { file: { type: string, format: binary } } }
          application/json: { schema: { $ref: "#/components/schemas/Thing" } }
          application/x-www-form-urlencoded: { schema: { $ref: "#/components/schemas/Thing" } }
      responses: { "204": { description: none } }
components:
  schemas:
    Thing: { type: object, required: [name], properties: { name: { type: string } } }
"##;

fn generate(yaml: &str) -> BTreeMap<String, String> {
    files(
        &[&ClientPlugin],
        &spec(yaml),
        &config(json!({ "plugins": { "ts": true, "client": true } })),
    )
}

fn warnings(yaml: &str) -> Vec<String> {
    warnings_with(yaml, json!({ "ts": true, "client": true }))
}

fn warnings_with(yaml: &str, plugins: serde_json::Value) -> Vec<String> {
    let parsed = spec(yaml);
    let cfg = config(json!({ "plugins": plugins }));
    let naming = specmint::naming::Naming::new(cfg.naming.clone()).unwrap();
    let ctx = PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &parsed,
    };
    ClientPlugin.warnings(&ctx, &["ts", "client"]).unwrap()
}

#[test]
fn every_method_gets_a_function() {
    let files = generate(BODIES);
    for (name, method) in [
        ("createThing", "POST"),
        ("patchThing", "PATCH"),
        ("deleteThing", "DELETE"),
        ("headThing", "HEAD"),
        ("thingOptions", "OPTIONS"),
        ("traceThing", "TRACE"),
        ("upload", "PUT"),
    ] {
        let file = &files[&format!("clients/{name}.ts")];
        assert!(
            file.contains(&format!("      method: '{method}',\n")),
            "{file}"
        );
        assert!(
            files["clients/index.ts"].contains(&format!("export {{ {name} }} from './{name}';")),
            "{name}"
        );
    }
}

#[test]
fn a_body_function_names_its_default_content_type_before_the_call_config() {
    let files = generate(PETSTORE);
    assert_eq!(
        files["clients/addPet.ts"],
        "import type { Options, RequestResult, Unwrappable } from '../.specmint/client';
import type { AddPetOptions, AddPetResponses } from '../types';
import { client, resolveThrowOnError, withUnwrap } from '../.specmint/client';

export function addPet<ThrowOnError extends boolean = true>(
  options: Options<AddPetOptions, ThrowOnError>,
): Unwrappable<RequestResult<AddPetResponses, ThrowOnError>> {
  const { client: apiClient = client, ...config } = options;

  return withUnwrap<RequestResult<AddPetResponses, ThrowOnError>>(
    apiClient<AddPetResponses, ThrowOnError>({
      method: 'POST',
      url: '/pet',
      contentType: { request: 'application/json' },
      ...config,
      throwOnError: resolveThrowOnError(config.throwOnError, true),
    }),
  );
}
"
    );
    assert!(!files["clients/deletePet.ts"].contains("contentType"));
}

#[test]
fn the_default_content_type_is_the_first_json_type_or_else_the_first() {
    let files = generate(BODIES);
    assert!(
        files["clients/pick.ts"].contains("      contentType: { request: 'application/json' },\n")
    );
    assert!(
        files["clients/patchThing.ts"]
            .contains("      contentType: { request: 'application/merge-patch+json' },\n")
    );
    assert!(
        files["clients/upload.ts"]
            .contains("      contentType: { request: 'multipart/form-data' },\n")
    );
    assert!(
        files["clients/putRawAny.ts"].contains("      contentType: { request: 'image/png' },\n")
    );
}

#[test]
fn form_encoding_goes_into_body_styles_that_a_call_can_override() {
    let files = generate(BODIES);
    assert!(
        files["clients/search.ts"].contains(
            "      ...config,\n      styles: { ...config.styles, body: { ids: { style: 'form', explode: false }, filter: { style: 'deepObject', explode: true }, meta: { contentType: 'application/json' }, ...config.styles?.body } },\n"
        ),
        "{}",
        files["clients/search.ts"]
    );
    assert!(
        files["clients/upload.ts"].contains(
            "styles: { ...config.styles, body: { meta: { contentType: 'application/json' }, ...config.styles?.body } },"
        ),
        "{}",
        files["clients/upload.ts"]
    );
}

#[test]
fn the_config_wires_in_only_the_form_media_types_the_spec_sends() {
    let files = generate(PETSTORE);
    assert_eq!(
        files[".specmint/config.ts"],
        "import type { ClientConfig } from './types';\n\nexport const defaultConfig: ClientConfig = {};\n"
    );
    assert!(!files.contains_key(".specmint/mediaTypes/urlencoded.ts"));
    assert!(!files.contains_key(".specmint/mediaTypes/formData.ts"));

    let files = generate(BODIES);
    assert_eq!(
        files[".specmint/config.ts"],
        "import type { ClientConfig } from './types';
import { multipartFormData } from './mediaTypes/formData';
import { urlencoded } from './mediaTypes/urlencoded';

export const defaultConfig: ClientConfig = {
  mediaTypes: { 'application/x-www-form-urlencoded': urlencoded, 'multipart/form-data': multipartFormData },
};
"
    );
    assert!(
        files[".specmint/mediaTypes/urlencoded.ts"].contains("export const urlencoded: MediaType")
    );
    assert!(
        files[".specmint/mediaTypes/formData.ts"]
            .contains("export const multipartFormData: MediaType")
    );

    let only_multipart = BODIES.replace(
        "application/x-www-form-urlencoded",
        "application/vnd.thing+json",
    );
    let files = generate(&only_multipart);
    assert!(
        files[".specmint/config.ts"]
            .contains("  mediaTypes: { 'multipart/form-data': multipartFormData },\n")
    );
    assert!(!files.contains_key(".specmint/mediaTypes/urlencoded.ts"));
}

#[test]
fn the_runtime_never_names_a_multipart_content_type_itself() {
    let files = generate(BODIES);
    assert!(
        files[".specmint/client.ts"]
            .contains("if (requestBody instanceof FormData) headers.delete('content-type');")
    );
}

#[test]
fn every_method_is_written_so_nothing_is_reported_as_skipped() {
    assert_eq!(warnings(PETSTORE), Vec::<String>::new());
    assert_eq!(warnings(BODIES), Vec::<String>::new());
}

#[test]
fn a_media_type_the_client_cannot_encode_is_reported() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    post:
      operationId: sendXml
      requestBody:
        content:
          application/json: { schema: { $ref: "#/components/schemas/Thing" } }
          application/xml: { schema: { $ref: "#/components/schemas/Thing" } }
          text/csv: { schema: { type: string } }
          application/x-yaml: { schema: { $ref: "#/components/schemas/Thing" } }
      responses: { "204": { description: none } }
  /b:
    head:
      operationId: headWithBody
      requestBody:
        content:
          application/json: { schema: { $ref: "#/components/schemas/Thing" } }
      responses: { "204": { description: none } }
components:
  schemas:
    Thing: { type: object, properties: { name: { type: string } } }
"##;
    assert_eq!(
        warnings(yaml),
        [
            "the client has no encoder for application/xml, so sendXml sends that body only when it is already encoded, such as a string or Blob, or when mediaTypes['application/xml'].encode is set",
            "the client has no encoder for application/x-yaml, so sendXml sends that body only when it is already encoded, such as a string or Blob, or when mediaTypes['application/x-yaml'].encode is set",
            "the client sends no body with a HEAD request, so the request body of headWithBody is not sent",
        ]
    );
}

#[test]
fn form_encodings_of_several_content_types_are_reported_when_only_one_can_apply() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    post:
      operationId: send
      requestBody:
        content:
          application/x-www-form-urlencoded:
            schema: { type: object, properties: { ids: { type: array, items: { type: integer } } } }
            encoding: { ids: { explode: false } }
          multipart/form-data:
            schema: { type: object, properties: { meta: { type: object } } }
            encoding: { meta: { contentType: application/json } }
      responses: { "204": { description: none } }
"##;
    let files = generate(yaml);
    assert!(
        files["clients/send.ts"]
            .contains("body: { ids: { explode: false }, ...config.styles?.body }"),
        "{}",
        files["clients/send.ts"]
    );
    assert_eq!(
        warnings(yaml),
        [
            "the client applies the encoding of one request content type per operation, so send uses the application/x-www-form-urlencoded encoding and ignores the one of multipart/form-data"
        ]
    );
}

#[test]
fn a_multipart_binary_property_behind_a_ref_that_stays_named_is_reported() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    post:
      operationId: send
      requestBody:
        content:
          multipart/form-data: { schema: { $ref: "#/components/schemas/Upload" } }
      responses: { "204": { description: none } }
components:
  schemas:
    Upload: { type: object, properties: { file: { type: string, format: binary } } }
"##;
    assert_eq!(warnings(yaml), Vec::<String>::new());
    assert_eq!(
        warnings_with(
            yaml,
            json!({ "ts": { "stripReadonly": false }, "client": true })
        ),
        [
            "the multipart body of send refers to Upload, whose binary properties are typed as string, so a Blob or File passed for one needs a cast"
        ]
    );
}
