use serde_json::json;
use specmint::testing::{PETSTORE, config, one_file, spec};
use specmint_plugin_ts::TsPlugin;
use specmint_plugin_zod::ZodPlugin;

const EVERY_PART: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets/{petId}:
    put:
      operationId: updatePet
      parameters:
        - { name: petId, in: path, required: true, schema: { type: integer } }
        - { name: dryRun, in: query, schema: { type: boolean } }
        - { name: X-Request-Id, in: header, required: true, schema: { type: string, format: uuid } }
        - { name: session, in: cookie, schema: { type: string } }
      requestBody:
        required: true
        content:
          application/json: { schema: { $ref: "#/components/schemas/Pet" } }
          multipart/form-data:
            schema:
              type: object
              required: [photo]
              properties: { photo: { type: string, format: binary } }
      responses:
        "200":
          description: ok
          headers: { X-Rate: { schema: { type: integer } } }
          content:
            application/json: { schema: { $ref: "#/components/schemas/Pet" } }
            application/xml: { schema: { $ref: "#/components/schemas/Pet" } }
        "404":
          description: missing
          content: { application/json: { schema: { $ref: "#/components/schemas/Problem" } } }
        default:
          description: failed
          content: { application/json: { schema: { $ref: "#/components/schemas/Problem" } } }
  /pets:
    delete:
      operationId: clearPets
      responses: { "204": { description: gone } }
components:
  schemas:
    Pet:
      type: object
      required: [id, name]
      properties:
        id: { type: integer, readOnly: true }
        name: { type: string }
    Problem:
      type: object
      required: [message]
      properties: { message: { type: string } }
"##;

fn zod(source: &str, plugins: serde_json::Value) -> String {
    one_file(
        &ZodPlugin,
        &spec(source),
        &config(json!({ "plugins": plugins })),
    )
}

fn every_part() -> String {
    zod(EVERY_PART, json!({ "ts": true, "zod": true }))
}

#[test]
fn every_parameter_gets_a_schema_named_after_its_location_and_name() {
    let zod = every_part();
    for line in [
        "export const updatePetPathPetIdSchema = z.int();",
        "export const updatePetQueryDryRunSchema = z.boolean().optional();",
        "export const updatePetHeaderXRequestIdSchema = z.uuid();",
        "export const updatePetCookieSessionSchema = z.string().optional();",
    ] {
        assert!(zod.contains(line), "{line}\n{zod}");
    }
}

#[test]
fn each_parameter_group_is_an_object_of_its_parameter_schemas() {
    let zod = every_part();
    for block in [
        "export const updatePetPathSchema = z.object({\n  petId: updatePetPathPetIdSchema\n});",
        "export const updatePetQuerySchema = z.object({\n  dryRun: updatePetQueryDryRunSchema\n});",
        "export const updatePetHeadersSchema = z.object({\n  'X-Request-Id': updatePetHeaderXRequestIdSchema\n});",
        "export const updatePetCookiesSchema = z.object({\n  session: updatePetCookieSessionSchema\n});",
    ] {
        assert!(zod.contains(block), "{block}\n{zod}");
    }
}

#[test]
fn each_response_status_gets_a_schema_and_several_content_types_get_one_each() {
    let zod = every_part();
    for line in [
        "export const updatePetStatus200JsonSchema = petSchema;",
        "export const updatePetStatus200XmlSchema = z.string();",
        "export const updatePetStatus200Schema = z.union([updatePetStatus200JsonSchema, updatePetStatus200XmlSchema]);",
        "export const updatePetStatus404Schema = problemSchema;",
        "export const updatePetStatusDefaultSchema = problemSchema;",
    ] {
        assert!(zod.contains(line), "{line}\n{zod}");
    }
}

#[test]
fn a_status_without_content_is_unknown() {
    let zod = every_part();
    assert!(
        zod.contains("export const clearPetsStatus204Schema = z.unknown();"),
        "{zod}"
    );
}

#[test]
fn the_success_and_error_schemas_follow_kubb() {
    let zod = every_part();
    assert!(
        zod.contains("export const updatePetResponseSchema = updatePetStatus200Schema;"),
        "{zod}"
    );
    assert!(
        zod.contains(
            "export const updatePetErrorSchema = z.union([updatePetStatus404Schema, updatePetStatusDefaultSchema]);"
        ),
        "{zod}"
    );
    assert!(
        zod.contains("export const clearPetsResponseSchema = clearPetsStatus204Schema;"),
        "{zod}"
    );
    assert!(!zod.contains("clearPetsErrorSchema"), "{zod}");
}

#[test]
fn response_headers_get_a_schema() {
    let zod = every_part();
    assert!(
        zod.contains(
            "export const updatePetStatus200HeadersSchema = z.object({\n  'X-Rate': z.int().optional()\n});"
        ),
        "{zod}"
    );
}

#[test]
fn the_request_body_drops_read_only_properties_as_its_type_does() {
    let zod = every_part();
    assert!(
        zod.contains("export const updatePetBodyJsonSchema = z.object({\n  name: z.string()\n});"),
        "{zod}"
    );
    assert!(
        zod.contains("export const updatePetBodySchema = updatePetBodyJsonSchema;"),
        "{zod}"
    );
}

#[test]
fn a_multipart_binary_property_is_a_blob() {
    let zod = every_part();
    assert!(
        zod.contains(
            "export const updatePetBodyFormDataSchema = z.object({\n  photo: z.instanceof(Blob)\n});"
        ),
        "{zod}"
    );
}

#[test]
fn the_request_body_keeps_read_only_properties_when_the_ts_plugin_does() {
    let zod = zod(
        EVERY_PART,
        json!({ "ts": { "stripReadonly": false }, "zod": true }),
    );
    assert!(
        zod.contains("export const updatePetBodyJsonSchema = petSchema;"),
        "{zod}"
    );
}

#[test]
fn zod_mini_writes_the_functional_forms() {
    let zod = zod(
        EVERY_PART,
        json!({ "ts": true, "zod": { "importPath": "zod/mini" } }),
    );
    assert!(
        zod.contains("export const updatePetQueryDryRunSchema = z.optional(z.boolean());"),
        "{zod}"
    );
    assert!(
        zod.contains("export const updatePetStatus200HeadersSchema = z.object({\n  'X-Rate': z.optional(z.int())\n});"),
        "{zod}"
    );
}

#[test]
fn inferred_types_cover_the_operation_schemas() {
    let zod = zod(
        EVERY_PART,
        json!({ "ts": true, "zod": { "inferred": true } }),
    );
    for line in [
        "export type UpdatePetPathSchemaType = z.infer<typeof updatePetPathSchema>;",
        "export type UpdatePetStatus200SchemaType = z.infer<typeof updatePetStatus200Schema>;",
        "export type UpdatePetBodySchemaType = z.infer<typeof updatePetBodySchema>;",
        "export type UpdatePetErrorSchemaType = z.infer<typeof updatePetErrorSchema>;",
    ] {
        assert!(zod.contains(line), "{line}\n{zod}");
    }
}

#[test]
fn every_petstore_operation_gets_schemas_for_the_parts_it_has() {
    let zod = zod(PETSTORE, json!({ "ts": true, "zod": true }));
    for name in [
        "getPetByIdPathPetIdSchema",
        "getPetByIdPathSchema",
        "getPetByIdStatus200Schema",
        "getPetByIdResponseSchema",
        "addPetBodySchema",
        "findPetsByStatusQuerySchema",
        "loginUserQuerySchema",
        "deletePetHeadersSchema",
    ] {
        assert!(
            zod.contains(&format!("export const {name} = ")),
            "{name}\n{zod}"
        );
    }
}

#[test]
fn a_spec_with_operations_and_no_component_schemas_still_writes_them() {
    let zod = zod(
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /ping:
    get:
      operationId: ping
      responses:
        "200": { description: ok, content: { text/plain: { schema: { type: string } } } }
"#,
        json!({ "ts": true, "zod": true }),
    );
    assert!(zod.starts_with("import * as z from 'zod';\n"), "{zod}");
    assert!(
        zod.contains("export const pingStatus200Schema = z.string();"),
        "{zod}"
    );
}

#[test]
fn an_operation_schema_name_taken_by_a_component_schema_takes_the_next_suffix_in_every_plugin() {
    let source = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      parameters:
        - { name: limit, in: query, schema: { type: integer } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
components:
  schemas:
    ListPetsQuery: { type: string }
    ListPetsQueryLimit: { type: integer }
"##;
    let zod = zod(source, json!({ "ts": true, "zod": true }));
    assert!(
        zod.contains("export const listPetsQuery_2Schema = z.object({\n  limit: listPetsQueryLimit_2Schema\n});"),
        "{zod}"
    );
    let types = one_file(
        &TsPlugin,
        &spec(source),
        &config(json!({ "plugins": { "ts": true, "zod": true } })),
    );
    assert!(types.contains("export type ListPetsQuery_2 = {"), "{types}");
}

#[test]
fn with_coercion_request_schemas_use_uncoerced_twins_and_responses_keep_coercing() {
    let zod = zod(
        EVERY_PART,
        json!({ "ts": true, "zod": { "coercion": true } }),
    );
    for line in [
        "export const updatePetPathPetIdSchema = z.int();",
        "export const petRequestSchema = z.object({",
        "export const updatePetBodyJsonSchema = z.object({",
        "export const updatePetStatus404Schema = problemSchema;",
    ] {
        assert!(zod.contains(line), "{line}\n{zod}");
    }
    assert!(!zod.contains("problemRequestSchema"), "{zod}");
}
