use serde_json::json;
use specmint::testing::{TINY, config, one_file, one_file_with_defaults, spec};
use specmint_plugin_msw::MswPlugin;

#[test]
fn writes_a_handler_per_operation() {
    let handlers = one_file(
        &MswPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "msw": { "parser": "faker", "baseURL": "*" } } })),
    );

    assert!(handlers.contains("export function listPetsHandler("));
    assert!(handlers.contains("listPetsHandler.response ="));
    assert!(handlers.contains("listPetsHandler.success ="));
    assert!(handlers.contains("export const listPetsHandlerResponse200"));
    assert!(handlers.contains("switch (status)"));
    assert!(handlers.contains("isResolver("));
    assert!(
        !handlers.contains("export const handlers ="),
        "no handlers barrel by default: consumers import the handlers they need:\n{handlers}"
    );
    assert!(!handlers.contains("generatedHandlers"));
    assert!(!handlers.contains("ResponseBuilders"));
    assert!(!handlers.contains("body as never"));
    assert!(handlers.contains("HttpResponse.json"));
    assert!(handlers.contains("createPetHandler("));
    assert!(
        handlers.contains("http.get(`${options?.baseURL ?? '*'}/pets/:petId`"),
        "OpenAPI `{{petId}}` must become MSW `:petId` or parameterized routes never match:\n{handlers}"
    );
    assert!(!handlers.contains("{petId}"));
    assert!(
        handlers.contains("keys.every((key) => key === 'status'"),
        "only a bare option bag counts as options, not an API body that has a `status` field:\n{handlers}"
    );
}

#[test]
fn the_handlers_option_exports_every_handler_and_create_handlers() {
    let handlers = one_file(
        &MswPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "msw": { "handlers": true } } })),
    );
    assert!(
        handlers.contains(
            "export function createHandlers(options?: HandlerUrlOptions) {\n  return [\n    listPetsHandler(undefined, options),\n    createPetHandler(undefined, options),\n    getPetHandler(undefined, options),\n  ] as const;\n}"
        ),
        "{handlers}"
    );
    assert!(
        handlers.contains("export const handlers = createHandlers();"),
        "{handlers}"
    );
}

#[test]
fn a_base_url_passed_at_runtime_replaces_the_configured_one() {
    let handlers = one_file(
        &MswPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "msw": { "baseURL": "https://staging.example.com/" } } })),
    );
    assert!(
        handlers.contains("  options?: HandlerUrlOptions,\n): HttpHandler {"),
        "{handlers}"
    );
    assert!(
        handlers.contains(
            "http.get(`${options?.baseURL ?? 'https://staging.example.com'}/pets/:petId`"
        ),
        "{handlers}"
    );
    assert!(
        handlers.contains("getPetHandler.path = 'https://staging.example.com/pets/:petId';"),
        "{handlers}"
    );
}

#[test]
fn an_empty_base_url_matches_the_relative_path() {
    let handlers = one_file(
        &MswPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "msw": { "baseURL": "" } } })),
    );
    assert!(
        handlers.contains("http.get(`${options?.baseURL ?? ''}/pets/:petId`"),
        "{handlers}"
    );
}

#[test]
fn quotes_backticks_and_template_markers_in_the_base_url_are_escaped() {
    let handlers = one_file(
        &MswPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "msw": { "baseURL": "https://a.test/it's/\\`${x}" } } })),
    );
    assert!(
        handlers.contains(
            r"http.get(`${options?.baseURL ?? 'https://a.test/it\'s/\\`${x}'}/pets/:petId`"
        ),
        "{handlers}"
    );
    assert!(
        handlers.contains(r"getPetHandler.path = 'https://a.test/it\'s/\\`${x}/pets/:petId';"),
        "{handlers}"
    );
}

#[test]
fn template_markers_in_a_path_are_escaped() {
    let handlers = one_file_with_defaults(
        &MswPlugin,
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /price/${amount}/`raw`:
    get:
      operationId: getPrice
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
"#,
    );
    assert!(
        handlers.contains(r"http.get(`${options?.baseURL ?? '*'}/price/\$:amount/\`raw\``"),
        "{handlers}"
    );
}

#[test]
fn without_a_parser_handlers_return_data_and_import_no_factories() {
    let handlers = one_file(
        &MswPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "msw": true } })),
    );
    assert!(!handlers.contains("./factories"), "{handlers}");
    assert!(!handlers.contains("createListPetsResponse"), "{handlers}");
    assert!(handlers.contains("from './types'"), "{handlers}");
}

#[test]
fn the_faker_parser_falls_back_to_factories() {
    let handlers = one_file(
        &MswPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "msw": { "parser": "faker" } } })),
    );
    assert!(handlers.contains("} from './factories';"), "{handlers}");
    assert!(handlers.contains("normalized.data ?? create"), "{handlers}");
}

#[test]
fn handlers_for_a_default_response_are_valid_typescript() {
    let handlers = one_file_with_defaults(
        &MswPlugin,
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets/{petId}:
    get:
      operationId: getPet
      parameters:
        - { name: petId, in: path, required: true, schema: { type: string } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
        "404": { description: missing }
        default:
          description: error
          content: { application/json: { schema: { type: object, properties: { message: { type: string } } } } }
"#,
    );

    assert!(
        handlers.contains("input?: HandlerInput<GetPetResponse, 200 | 404 | number>,"),
        "`default` is not a status, so any status goes:\n{handlers}"
    );
    assert!(
        !handlers.contains("case default"),
        "`default` is not a switch case:\n{handlers}"
    );
    assert!(!handlers.contains("[default]"), "{handlers}");
    assert!(
        handlers.contains(
            "  default: (data: GetPetStatusDefault, status = 500) => HttpResponse.json(data, { status }),"
        ),
        "{handlers}"
    );
    assert!(
        handlers.contains(
            "export const getPetHandlerResponseDefault = getPetHandler.response.default;"
        ),
        "{handlers}"
    );
}

#[test]
fn a_range_success_answers_with_the_first_status_of_its_class() {
    let handlers = one_file_with_defaults(
        &MswPlugin,
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /payments:
    get:
      operationId: listPayments
      responses:
        "2XX": { description: ok, content: { application/json: { schema: { type: string } } } }
"#,
    );
    assert!(
        handlers.contains("    const status = normalized.status ?? 200;"),
        "{handlers}"
    );
    assert!(
        handlers.contains("listPaymentsHandler.success = listPaymentsHandler.response['2XX'];"),
        "{handlers}"
    );
}

#[test]
fn a_range_response_gets_a_quoted_key_and_a_lowercase_helper_name_as_kubb_v5_does() {
    let handlers = one_file_with_defaults(
        &MswPlugin,
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /things:
    get:
      operationId: listThings
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
        "4XX": { description: bad, content: { application/json: { schema: { type: string } } } }
"#,
    );
    assert!(
        handlers.contains(
            "  '4XX': (data: ListThingsStatus4xx, status = 400) => HttpResponse.json(data, { status }),"
        ),
        "{handlers}"
    );
    assert!(
        handlers.contains(
            "export const listThingsHandlerResponse4xx = listThingsHandler.response['4XX'];"
        ),
        "{handlers}"
    );
}

#[test]
fn handlers_without_a_default_response_keep_their_exact_status_type() {
    let handlers = one_file_with_defaults(&MswPlugin, TINY);
    assert!(
        handlers.contains("input?: HandlerInput<ListPetsResponse, 200 | 400>,"),
        "{handlers}"
    );
    assert!(!handlers.contains("| number>"), "{handlers}");
}

#[test]
fn a_spec_without_operations_writes_no_msw_imports_or_helpers() {
    let handlers = one_file(
        &MswPlugin,
        &spec(
            "openapi: 3.0.3\ninfo: { title: t, version: '1' }\npaths: {}\ncomponents:\n  schemas:\n    Pet: { type: object, properties: { id: { type: string } } }\n",
        ),
        &config(json!({})),
    );
    assert!(!handlers.contains("from 'msw'"), "{handlers}");
    assert!(!handlers.contains("normalizeHandlerInput"), "{handlers}");
}

#[test]
fn handlers_import_only_the_response_types_they_use_and_pin_the_status_type() {
    let handlers = one_file(
        &MswPlugin,
        &spec(
            "openapi: 3.0.3\ninfo: { title: t, version: '1' }\npaths:\n  /pets/{id}:\n    delete:\n      operationId: deletePet\n      parameters: [{ name: id, in: path, required: true, schema: { type: string } }]\n      responses:\n        \"400\": { description: bad }\n",
        ),
        &config(json!({})),
    );
    assert!(
        handlers.contains("normalizeHandlerInput<unknown, 400>(input)"),
        "{handlers}"
    );
    assert!(
        !handlers.contains("DeletePetMutationResponse"),
        "{handlers}"
    );
}

const EXAMPLES: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets/{id}:
    get:
      operationId: getPet
      parameters: [{ name: id, in: path, required: true, schema: { type: string } }]
      responses:
        "200":
          description: ok
          headers:
            X-Rate-Limit: { schema: { type: integer }, example: 100 }
            X-Mode: { schema: { type: string, enum: [fast, slow] } }
            X-Trace: { schema: { type: string } }
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Pet" }
              examples:
                rex: { $ref: "#/components/examples/Rex" }
        "404":
          description: missing
          content: { application/problem+json: { schema: { $ref: "#/components/schemas/Pet" }, example: { name: 1 } } }
  /greeting:
    get:
      operationId: getGreeting
      responses:
        "200": { description: ok, content: { text/plain: { schema: { type: string }, example: hello } } }
        "201": { description: ok, content: { text/plain: { schema: { type: integer } } } }
        "202": { description: ok, content: { application/xml: { schema: { type: string }, examples: { remote: { externalValue: "https://example.com/a.xml" } } } } }
        "203": { description: ok, content: { application/octet-stream: { schema: { type: string, format: binary } } } }
        "206": { description: ok, content: { text/csv: { schema: { $ref: "#/components/schemas/Pet" } } } }
  /plain:
    get:
      operationId: getPlain
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Pet" } } } }
components:
  examples:
    Rex: { value: { name: Rex, status: sold } }
  schemas:
    Pet:
      type: object
      required: [name]
      properties:
        name: { type: string }
        status: { type: string, enum: [available, sold] }
"##;

fn msw_warnings(yaml: &str, parser: &str) -> Vec<String> {
    let parsed = spec(yaml);
    let cfg = config(json!({ "plugins": { "msw": { "parser": parser } } }));
    let naming = specmint::naming::Naming::new(cfg.naming.clone()).unwrap();
    let ctx = specmint::plugin::PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &parsed,
    };
    specmint::plugin::Plugin::warnings(&MswPlugin, &ctx, &["ts", "faker", "msw"]).unwrap()
}

#[test]
fn a_spec_example_is_the_default_body_before_faker_data_with_the_spec_headers() {
    let handlers = one_file(
        &MswPlugin,
        &spec(EXAMPLES),
        &config(json!({ "plugins": { "msw": { "parser": "faker" } } })),
    );
    assert!(
        handlers.contains(
            "        const body: GetPetStatus200 = normalized.data ?? ({\"name\":\"Rex\",\"status\":\"sold\"} as unknown as GetPetStatus200);\n        return HttpResponse.json(body, { status: 200, headers: { 'X-Rate-Limit': '100', 'X-Mode': 'fast' } });"
        ),
        "{handlers}"
    );
    assert!(
        handlers.contains(
            "  200: (data: GetPetStatus200) => HttpResponse.json(data, { status: 200, headers: { 'X-Rate-Limit': '100', 'X-Mode': 'fast' } }),"
        ),
        "{handlers}"
    );
    assert!(
        handlers.contains("const body: GetPlainStatus200 = normalized.data ?? createGetPlainResponse();\n        return HttpResponse.json(body, { status: 200 });"),
        "an operation without examples keeps its faker fallback:\n{handlers}"
    );
}

#[test]
fn handlers_send_each_media_type_with_its_msw_helper_and_content_type() {
    let handlers = one_file_with_defaults(&MswPlugin, EXAMPLES);
    for line in [
        "const body: GetGreetingStatus200 = normalized.data ?? (\"hello\" as unknown as GetGreetingStatus200);\n        return HttpResponse.text(body, { status: 200 });",
        "  201: (data: GetGreetingStatus201) => HttpResponse.text(data?.toString(), { status: 201 }),",
        "  202: (data: GetGreetingStatus202) => HttpResponse.xml(data, { status: 202, headers: { 'Content-Type': 'application/xml' } }),",
        "  203: (data: GetGreetingStatus203) => new HttpResponse(data, { status: 203, headers: { 'Content-Type': 'application/octet-stream' } }),",
        "  206: (data: GetGreetingStatus206) => HttpResponse.text(JSON.stringify(data), { status: 206, headers: { 'Content-Type': 'text/csv' } }),",
        "  404: (data: GetPetStatus404) => HttpResponse.json(data, { status: 404, headers: { 'Content-Type': 'application/problem+json' } }),",
    ] {
        assert!(handlers.contains(line), "{line}\n{handlers}");
    }
}

#[test]
fn a_status_with_json_and_xml_sends_a_string_as_xml() {
    let handlers = one_file_with_defaults(
        &MswPlugin,
        "openapi: 3.0.3\ninfo: { title: t, version: '1' }\npaths:\n  /pet:\n    get:\n      operationId: getPet\n      responses:\n        \"200\":\n          description: ok\n          content:\n            application/json: { schema: { type: object, properties: { id: { type: integer } } } }\n            application/xml: { schema: { type: string } }\n",
    );
    let line = "  200: (data: GetPetStatus200) => typeof data === 'string' ? HttpResponse.xml(data, { status: 200, headers: { 'Content-Type': 'application/xml' } }) : HttpResponse.json(data, { status: 200 }),";
    assert!(handlers.contains(line), "{handlers}");
}

#[test]
fn examples_and_headers_handlers_cannot_use_are_warnings_with_their_location() {
    assert_eq!(
        msw_warnings(EXAMPLES, "data"),
        [
            "the X-Trace header of the 200 response of getPet has no example, so handlers don't set it",
            "the example of the 404 response of getPet (application/problem+json) doesn't match its schema (`$.name` should be a string), so its handler falls back to the data it is given",
            "the example `remote` of the 202 response of getGreeting (application/xml) is only an externalValue (https://example.com/a.xml), which handlers can't inline, so its handler falls back to the data it is given",
            "the 206 response of getGreeting is text/csv but its schema is not a string, so its handler sends the body as JSON text",
        ]
    );
    assert!(
        msw_warnings(EXAMPLES, "faker")
            .iter()
            .all(|warning| !warning.contains("404 response of getPet")
                || warning.ends_with("falls back to the data it is given")),
        "only the success status falls back to faker data"
    );
}
