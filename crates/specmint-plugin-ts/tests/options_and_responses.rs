use serde_json::json;
use specmint::plugin::naming_for;
use specmint::testing::{config, one_file, one_file_with_defaults, spec};
use specmint_plugin_ts::{OperationTypes, TsPlugin};

const PETSTORE_SLICE: &str = r##"
openapi: 3.0.3
info: { title: petstore slice, version: "1" }
paths:
  /pet:
    put:
      operationId: updatePet
      requestBody:
        required: true
        content:
          application/json: { schema: { $ref: "#/components/schemas/Pet" } }
          application/xml: { schema: { $ref: "#/components/schemas/Pet" } }
      responses:
        "200":
          description: ok
          content:
            application/json: { schema: { $ref: "#/components/schemas/Pet" } }
            application/xml: { schema: { $ref: "#/components/schemas/Pet" } }
        "400": { description: bad }
        default: { description: error }
  /pet/findByStatus:
    get:
      operationId: findPetsByStatus
      parameters:
        - { name: status, in: query, schema: { type: string } }
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { type: array, items: { $ref: "#/components/schemas/Pet" } }
  /pet/{petId}:
    get:
      operationId: getPetById
      parameters:
        - { name: petId, in: path, required: true, schema: { type: integer } }
      responses:
        "200":
          description: ok
          content:
            application/json: { schema: { $ref: "#/components/schemas/Pet" } }
        4XX: { description: client error }
  /user/login:
    get:
      operationId: loginUser
      responses:
        "200":
          description: ok
          headers:
            X-Rate-Limit: { $ref: "#/components/headers/RateLimit" }
            X-Expires-After:
              required: true
              schema: { type: string, format: date-time }
            Content-Type:
              schema: { type: string }
          content:
            application/json: { schema: { type: string } }
        "429":
          description: slow down
          headers:
            X-Rate-Limit: { $ref: "#/components/headers/RateLimit" }
            X-Expires-After:
              required: true
              schema: { type: string, format: date-time }
components:
  headers:
    RateLimit:
      schema: { type: integer }
  schemas:
    Pet:
      type: object
      required: [name]
      properties:
        name: { type: string }
"##;

fn petstore_types() -> String {
    one_file_with_defaults(&TsPlugin, PETSTORE_SLICE)
}

#[test]
fn every_operation_gets_an_options_type_with_only_the_parts_it_has() {
    let types = petstore_types();

    assert!(
        types.contains(
            "export type GetPetByIdOptions = {\n  body?: never;\n  path: GetPetByIdPath;\n  query?: never;\n  headers?: never;\n};"
        ),
        "{types}"
    );
    assert!(
        types.contains(
            "export type FindPetsByStatusOptions = {\n  body?: never;\n  path?: never;\n  query?: FindPetsByStatusQuery;\n  headers?: never;\n};"
        ),
        "{types}"
    );
    assert!(!types.contains("cookies"), "{types}");
}

#[test]
fn every_operation_gets_a_responses_type_keyed_by_status_code() {
    let types = petstore_types();

    assert!(
        types.contains(
            "export type GetPetByIdResponses = {\n  '200': GetPetByIdStatus200;\n  '4xx': GetPetByIdStatus4xx;\n};"
        ),
        "{types}"
    );
}

#[test]
fn a_status_with_several_content_types_gets_one_responses_entry_per_content_type() {
    let types = petstore_types();

    assert!(
        types.contains("export type UpdatePetStatus200Json = Pet;")
            && types.contains("export type UpdatePetStatus200Xml = string;"),
        "{types}"
    );
    assert!(
        types.contains(
            "export type UpdatePetResponses = {\n  '200':\n    | { contentType: 'application/json'; data: UpdatePetStatus200Json }\n    | { contentType: 'application/xml'; data: UpdatePetStatus200Xml };\n  '400': UpdatePetStatus400;\n  default: UpdatePetStatusDefault;\n};"
        ),
        "{types}"
    );
}

#[test]
fn a_request_body_with_several_content_types_pairs_each_with_its_content_type_in_the_options() {
    let types = petstore_types();

    assert!(
        types.contains("export type UpdatePetBodyJson = ")
            && types.contains("export type UpdatePetBodyXml = "),
        "{types}"
    );
    assert!(
        types.contains(
            "  | {\n      body: UpdatePetBodyJson;\n      path?: never;\n      query?: never;\n      headers?: never;\n      contentType?: 'application/json' | { request: 'application/json' };\n    }"
        ),
        "{types}"
    );
    assert!(
        types.contains(
            "      contentType: 'application/xml' | { request: 'application/xml' };\n    };"
        ),
        "{types}"
    );
}

#[test]
fn a_status_that_defines_headers_gets_a_headers_type_and_repeats_alias_the_first() {
    let types = petstore_types();

    assert!(
        types.contains(
            "export type LoginUserStatus200Headers = {\n  'X-Rate-Limit'?: number;\n  'X-Expires-After': string;\n};"
        ),
        "{types}"
    );
    assert!(
        types.contains("export type LoginUserStatus429Headers = LoginUserStatus200Headers;"),
        "{types}"
    );
    assert!(!types.contains("'Content-Type'"), "{types}");
    assert!(!types.contains("GetPetByIdStatus200Headers"), "{types}");
}

#[test]
fn an_operation_with_every_parameter_location_gets_a_cookies_type_and_optional_cookies_option() {
    let types = one_file_with_defaults(
        &TsPlugin,
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /reports/{id}:
    get:
      operationId: getReport
      parameters:
        - { name: id, in: path, required: true, schema: { type: string } }
        - { name: page, in: query, required: true, schema: { type: integer } }
        - { name: X-Trace, in: header, schema: { type: string } }
        - { name: session, in: cookie, required: true, schema: { type: string } }
      responses:
        "204": { description: none }
"#,
    );

    assert!(
        types.contains("export type GetReportCookies = {\n  session: string;\n};"),
        "{types}"
    );
    assert!(
        types.contains(
            "export type GetReportOptions = {\n  body?: never;\n  path: GetReportPath;\n  query: GetReportQuery;\n  headers?: GetReportHeaders;\n  cookies?: GetReportCookies;\n};"
        ),
        "{types}"
    );
}

#[test]
fn options_and_responses_named_like_a_schema_get_a_suffix() {
    let spec = spec(
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
components:
  schemas:
    ListPetsOptions: { type: string }
    ListPetsResponses: { type: string }
"#,
    );
    let types = one_file(&TsPlugin, &spec, &config(json!({})));

    let naming = naming_for(
        [&TsPlugin as &dyn specmint::plugin::Plugin],
        &config(json!({ "plugins": { "ts": true } })),
        &spec,
    )
    .unwrap();
    let operation_types = OperationTypes::new(&naming, &spec);
    let names = operation_types.iter().next().unwrap();
    assert_eq!(names.options(), "ListPetsOptions_2");
    assert_eq!(names.responses(), "ListPetsResponses_2");
    assert_eq!(types.matches("export type ListPetsOptions =").count(), 1);
    assert!(
        types.contains("export type ListPetsOptions_2 = {")
            && types.contains("export type ListPetsResponses_2 = {"),
        "{types}"
    );
}

fn types_for_responses(responses: &str) -> String {
    one_file_with_defaults(
        &TsPlugin,
        &format!(
            r##"
openapi: 3.0.3
info: {{ title: t, version: "1" }}
paths:
  /things:
    get:
      operationId: getThing
      responses:
{responses}
components:
  schemas:
    Thing:
      type: object
      properties:
        name: {{ type: string }}
"##
        ),
    )
}

#[test]
fn a_status_with_one_content_type_that_has_a_schema_stays_the_plain_status_reference() {
    let types = types_for_responses(
        r##"        "200":
          description: ok
          content:
            application/json: { schema: { $ref: "#/components/schemas/Thing" } }
            application/xml: {}"##,
    );

    assert!(
        types.contains("export type GetThingResponses = {\n  '200': GetThingStatus200;\n};"),
        "{types}"
    );
    assert!(!types.contains("GetThingStatus200Json"), "{types}");
}

#[test]
fn binary_content_types_are_a_blob_and_text_content_types_are_a_string() {
    let types = types_for_responses(
        r##"        "200":
          description: ok
          content:
            image/png: { schema: { type: string, format: binary } }
            application/pdf: { schema: { $ref: "#/components/schemas/Thing" } }
            text/plain: { schema: { $ref: "#/components/schemas/Thing" } }
            application/xml: { schema: { $ref: "#/components/schemas/Thing" } }"##,
    );

    assert!(
        types.contains("export type GetThingStatus200Pdf = Blob;")
            && types.contains("export type GetThingStatus200Png = Blob;")
            && types.contains("export type GetThingStatus200Plain = string;")
            && types.contains("export type GetThingStatus200Xml = string;"),
        "{types}"
    );
}

#[test]
fn json_and_vendor_json_content_types_keep_their_schema() {
    let types = types_for_responses(
        r##"        "200":
          description: ok
          content:
            application/json: { schema: { $ref: "#/components/schemas/Thing" } }
            application/vnd.api+json: { schema: { $ref: "#/components/schemas/Thing" } }
            application/vnd.ms-excel: { schema: { $ref: "#/components/schemas/Thing" } }"##,
    );

    assert!(
        types.contains("export type GetThingStatus200Json = Thing;")
            && types.contains("export type GetThingStatus200VndApiJson = Thing;")
            && types.contains("export type GetThingStatus200VndMsExcel = Thing;"),
        "{types}"
    );
}

#[test]
fn content_types_that_differ_only_in_parameters_get_numbered_names() {
    let types = types_for_responses(
        r##"        "200":
          description: ok
          content:
            application/json: { schema: { $ref: "#/components/schemas/Thing" } }
            application/json; charset=utf-8: { schema: { $ref: "#/components/schemas/Thing" } }"##,
    );

    assert!(
        types.contains("export type GetThingStatus200Json = Thing;")
            && types.contains("export type GetThingStatus200Json_2 = Thing;"),
        "{types}"
    );
}

fn types_for_request_body(content: &str) -> String {
    one_file_with_defaults(
        &TsPlugin,
        &format!(
            r##"
openapi: 3.0.3
info: {{ title: t, version: "1" }}
paths:
  /things:
    post:
      operationId: sendThing
      requestBody:
        required: true
        content:
{content}
      responses:
        "204": {{ description: none }}
components:
  schemas:
    Thing:
      type: object
      properties:
        name: {{ type: string }}
        photo: {{ type: string, format: binary }}
"##
        ),
    )
}

#[test]
fn a_binary_request_body_is_a_blob() {
    let types = types_for_request_body(
        "          application/octet-stream: { schema: { type: string, format: binary } }",
    );
    assert!(
        types.contains("export type SendThingBody = Blob;"),
        "{types}"
    );
    assert!(types.contains("  body: SendThingBody;\n"), "{types}");
}

#[test]
fn a_request_body_without_a_schema_is_typed_by_its_media_type() {
    let types = types_for_request_body("          image/png: {}");
    assert!(
        types.contains("export type SendThingBody = Blob;"),
        "{types}"
    );
    let types = types_for_request_body("          text/plain: {}");
    assert!(
        types.contains("export type SendThingBody = string;"),
        "{types}"
    );
    let types = types_for_request_body("          application/xml: {}");
    assert!(
        types.contains("export type SendThingBody = unknown;"),
        "{types}"
    );
}

#[test]
fn binary_properties_of_an_inline_multipart_body_are_blobs() {
    let types = types_for_request_body(
        "          multipart/form-data:
            schema:
              type: object
              properties:
                file: { type: string, format: binary }
                files: { type: array, items: { type: string, format: binary } }
                thing: { $ref: \"#/components/schemas/Thing\" }
                note: { type: string }",
    );
    assert!(
        types.contains("  file?: Blob;\n  files?: Blob[];\n  thing?: {\n  name?: string;\n  photo?: Blob;\n};\n  note?: string;\n"),
        "{types}"
    );
    assert!(
        types.contains("export type Thing = {\n  name?: string;\n  photo?: Blob;\n};"),
        "{types}"
    );
}

#[test]
fn the_first_json_request_content_type_is_the_one_the_options_may_leave_out() {
    let types = types_for_request_body(
        "          multipart/form-data: { schema: { type: object, properties: { file: { type: string, format: binary } } } }
          application/json: { schema: { $ref: \"#/components/schemas/Thing\" } }
          application/octet-stream: {}",
    );
    assert!(
        types.contains("export type SendThingBodyFormData = {\n  file?: Blob;\n};"),
        "{types}"
    );
    assert!(
        types.contains("export type SendThingBodyOctetStream = Blob;"),
        "{types}"
    );
    assert!(
        types.contains(
            "      contentType: 'multipart/form-data' | { request: 'multipart/form-data' };\n"
        ),
        "{types}"
    );
    assert!(
        types.contains(
            "      contentType?: 'application/json' | { request: 'application/json' };\n"
        ),
        "{types}"
    );
    assert!(
        types.contains("      contentType: 'application/octet-stream' | { request: 'application/octet-stream' };\n"),
        "{types}"
    );
}

const SHARED_BINARY: &str = r##"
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
  /zip:
    put:
      operationId: putZip
      requestBody:
        content:
          application/zip: { schema: { type: string, format: binary } }
      responses: { "204": { description: none } }
components:
  schemas:
    Upload:
      type: object
      properties:
        file: { type: string, format: binary }
        photo: { type: string, contentMediaType: image/png }
        scan: { type: string, contentMediaType: image/png, contentEncoding: base64 }
"##;

#[test]
fn files_of_a_multipart_only_schema_and_of_any_binary_media_type_are_blobs() {
    let types = one_file_with_defaults(&TsPlugin, SHARED_BINARY);
    assert!(
        types.contains(
            "export type Upload = {\n  file?: Blob;\n  photo?: Blob;\n  scan?: string;\n};"
        ),
        "{types}"
    );
    assert!(types.contains("export type PutZipBody = Blob;"), "{types}");
}

#[test]
fn a_schema_that_json_shares_keeps_its_files_as_strings() {
    let shared = SHARED_BINARY.replace(
        "multipart/form-data: { schema: { $ref: \"#/components/schemas/Upload\" } }",
        "multipart/form-data: { schema: { $ref: \"#/components/schemas/Upload\" } }\n          application/json: { schema: { $ref: \"#/components/schemas/Upload\" } }",
    );
    let types = one_file_with_defaults(&TsPlugin, &shared);
    assert!(
        types.contains("export type Upload = {\n  file?: string;\n"),
        "{types}"
    );
}

#[test]
fn the_body_type_follows_the_default_content_type() {
    let types = types_for_request_body(
        "          text/plain: { schema: { type: string } }\n          application/vnd.a+json: { schema: { type: integer } }",
    );
    assert!(
        types.contains("export type SendThingBody = number;"),
        "{types}"
    );
}

#[test]
fn a_json_request_content_type_without_a_schema_does_not_hide_a_later_schema() {
    let types = types_for_request_body(
        "          application/vnd.a+json: {}\n          application/json: { schema: { type: integer } }",
    );
    assert!(
        types.contains("export type SendThingBody = number;"),
        "{types}"
    );
}

#[test]
fn a_request_body_variant_keeps_write_only_properties_without_strip_readonly() {
    let types = one_file(
        &TsPlugin,
        &spec(
            r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    post:
      operationId: send
      requestBody:
        content:
          application/json: { schema: { type: object, properties: { secret: { type: string, writeOnly: true } } } }
          multipart/form-data: { schema: { type: object, properties: { token: { type: string, writeOnly: true } } } }
      responses: { "204": { description: none } }
"##,
        ),
        &config(json!({ "plugins": { "ts": { "stripReadonly": false } } })),
    );
    assert!(
        types.contains("export type SendBodyJson = {\n  secret?: string;\n};"),
        "{types}"
    );
    assert!(
        types.contains("export type SendBodyFormData = {\n  token?: string;\n};"),
        "{types}"
    );
}

#[test]
fn a_recursive_request_body_names_the_type_where_it_repeats_and_is_reported() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    post:
      operationId: send
      requestBody: { content: { application/json: { schema: { $ref: "#/components/schemas/Node" } } } }
      responses: { "204": { description: none } }
components:
  schemas:
    Node:
      type: object
      properties:
        id: { type: string, readOnly: true }
        child: { $ref: "#/components/schemas/Node" }
"##;
    let types = one_file_with_defaults(&TsPlugin, yaml);
    assert!(
        types.contains("export type SendBody = {\n  child?: Node;\n};"),
        "{types}"
    );

    let parsed = spec(yaml);
    let cfg = config(json!({ "plugins": { "ts": true } }));
    let naming = naming_for([&TsPlugin as &dyn specmint::plugin::Plugin], &cfg, &parsed).unwrap();
    let ctx = specmint::plugin::PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &parsed,
    };
    assert_eq!(
        specmint::plugin::Plugin::warnings(&TsPlugin, &ctx, &["ts"]).unwrap(),
        [
            "the request body of send is recursive through Node, so Node keeps its read-only properties below the first level"
        ]
    );
}
