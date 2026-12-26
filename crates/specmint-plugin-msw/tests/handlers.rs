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
