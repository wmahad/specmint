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
      ...config,
      contentType: config.contentType ?? { request: 'application/json' },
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
        files["clients/pick.ts"].contains(
            "      contentType: config.contentType ?? { request: 'application/json' },\n"
        )
    );
    assert!(files["clients/patchThing.ts"].contains(
        "      contentType: config.contentType ?? { request: 'application/merge-patch+json' },\n"
    ));
    assert!(files["clients/upload.ts"].contains(
        "      contentType: config.contentType ?? { request: 'multipart/form-data' },\n"
    ));
    assert!(
        files["clients/putRawAny.ts"]
            .contains("      contentType: config.contentType ?? { request: 'image/png' },\n")
    );
}

#[test]
fn form_encodings_are_written_per_media_type_and_a_call_can_override_them() {
    let files = generate(BODIES);
    assert!(
        files["clients/search.ts"].contains(
            "styles: { ...config.styles, encodings: { 'application/x-www-form-urlencoded': { ids: { style: 'form', explode: false }, filter: { style: 'deepObject', explode: true }, meta: { contentType: 'application/json' } }, ...config.styles?.encodings } },"
        ),
        "{}",
        files["clients/search.ts"]
    );
}

#[test]
fn the_media_type_table_holds_only_the_form_encoders_the_spec_sends() {
    let files = generate(PETSTORE);
    let table = &files[".specmint/config.ts"];
    assert!(
        table.contains("export const defaultMediaTypes: MediaTypes = {"),
        "{table}"
    );
    assert!(table.contains("  'text/plain': plainText,\n"), "{table}");
    assert!(!table.contains("multipartFormData"), "{table}");
    assert!(!files.contains_key(".specmint/mediaTypes/formData.ts"));

    let files = generate(BODIES);
    let table = &files[".specmint/config.ts"];
    assert!(
        table.contains("  'multipart/form-data': multipartFormData,\n"),
        "{table}"
    );
    assert!(
        table.contains("  'application/x-www-form-urlencoded': urlencoded,\n"),
        "{table}"
    );
    assert!(
        table.contains("export const defaultConfig: ClientConfig = {};\n"),
        "{table}"
    );
}

#[test]
fn a_trace_operation_gets_no_function_and_a_warning() {
    assert!(!generate(BODIES).contains_key("clients/traceThing.ts"));
    assert_eq!(
        warnings(BODIES),
        ["fetch cannot send a TRACE request, so the client writes no function for traceThing"]
    );
}

#[test]
fn what_a_multipart_encoding_asks_for_and_cannot_be_sent_is_reported() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    post:
      operationId: send
      requestBody:
        content:
          multipart/form-data:
            schema: { type: object, properties: { meta: { type: object }, doc: { type: string } } }
            encoding:
              meta: { contentType: application/xml }
              doc: { contentType: application/xml, headers: { X-Trace: { schema: { type: string } } } }
      responses: { "204": { description: none } }
"##;
    assert_eq!(
        warnings(yaml),
        [
            "the client cannot encode application/xml, so send takes the meta part of its multipart/form-data body only already encoded, or with mediaTypes['application/xml'].encode set",
            "the client cannot set headers on a multipart part, so the X-Trace header of the doc part of send is not sent",
        ]
    );
}

#[test]
fn a_wildcard_or_unknown_media_type_with_a_structured_body_is_reported() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    post:
      operationId: send
      requestBody:
        content:
          text/vnd.x+xml: { schema: { type: object } }
          "*/*": { schema: { type: object } }
          image/*: {}
          application/zip: { schema: { type: string, format: binary } }
          text/plain: { schema: { type: integer } }
          text/x.y+json: { schema: { type: object } }
      responses: { "204": { description: none } }
"##;
    assert_eq!(
        warnings(yaml),
        [
            "the client has no encoder for text/vnd.x+xml, so send sends that body only when it is already encoded, such as a string or Blob, or when mediaTypes['text/vnd.x+xml'].encode is set",
            "*/* is not a media type the client can send, so send sends that body only when it is already encoded, such as a string or Blob, and structured values need a concrete contentType",
        ]
    );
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
fn nothing_is_reported_for_the_petstore() {
    assert_eq!(warnings(PETSTORE), Vec::<String>::new());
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
fn a_referenced_multipart_schema_is_reported_only_when_json_shares_it() {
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
    let plugins = json!({ "ts": { "stripReadonly": false }, "client": true });
    assert_eq!(warnings_with(yaml, plugins.clone()), Vec::<String>::new());
    let shared = yaml.replace(
        "responses: { \"204\": { description: none } }",
        "responses: { \"200\": { description: ok, content: { application/json: { schema: { $ref: \"#/components/schemas/Upload\" } } } } }",
    );
    assert_eq!(
        warnings_with(&shared, plugins),
        [
            "the request body of send refers to Upload, which JSON also uses, so its binary properties are typed as string and a Blob or File passed for one needs a cast"
        ]
    );
}

#[test]
fn a_component_request_body_keeps_its_encoding_and_allow_reserved() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    post:
      operationId: send
      requestBody: { $ref: "#/components/requestBodies/Form" }
      responses: { "204": { description: none } }
components:
  requestBodies:
    Form:
      content:
        application/x-www-form-urlencoded:
          schema: { type: object, properties: { link: { type: string }, ids: { type: array, items: { type: integer } } } }
          encoding:
            link: { allowReserved: true }
            ids: { explode: false }
"##;
    let files = generate(yaml);
    assert!(
        files["clients/send.ts"].contains(
            "encodings: { 'application/x-www-form-urlencoded': { link: { allowReserved: true }, ids: { explode: false } }, ...config.styles?.encodings }"
        ),
        "{}",
        files["clients/send.ts"]
    );
}
