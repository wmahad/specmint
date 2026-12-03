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
        handlers.contains("http.get('*/pets/:petId'"),
        "OpenAPI `{{petId}}` must become MSW `:petId` or parameterized routes never match:\n{handlers}"
    );
    assert!(!handlers.contains("{petId}"));
    assert!(
        handlers.contains("keys.every((key) => key === 'status'"),
        "only a bare option bag counts as options, not an API body that has a `status` field:\n{handlers}"
    );
}

#[test]
fn the_handlers_barrel_is_opt_in() {
    let handlers = one_file(
        &MswPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "msw": { "parser": "data", "handlers": true } } })),
    );
    assert!(
        handlers.contains("export const handlers = ["),
        "handlers: true should emit a kubb-style handlers array:\n{handlers}"
    );
    assert!(handlers.contains("listPetsHandler(),"));
}

#[test]
fn the_data_parser_imports_types_and_not_factories() {
    let handlers = one_file(
        &MswPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "msw": { "parser": "data" } } })),
    );
    assert!(!handlers.contains("./factories"), "{handlers}");
    assert!(handlers.contains("from './types'"), "{handlers}");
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
        handlers.contains("input?: HandlerInput<GetPetQueryResponse, 200 | 404 | number>,"),
        "`default` is not a status, so any status goes:\n{handlers}"
    );
    assert!(
        !handlers.contains("case default"),
        "`default` is not a switch case:\n{handlers}"
    );
    assert!(!handlers.contains("[default]"), "{handlers}");
    assert!(
        handlers.contains(
            "  default: (data: GetPetdefault, status = 500) => HttpResponse.json(data, { status }),"
        ),
        "{handlers}"
    );
    assert!(
        handlers.contains(
            "export const getPetHandlerResponsedefault = getPetHandler.response.default;"
        ),
        "{handlers}"
    );
}

#[test]
fn handlers_without_a_default_response_keep_their_exact_status_type() {
    let handlers = one_file_with_defaults(&MswPlugin, TINY);
    assert!(
        handlers.contains("input?: HandlerInput<ListPetsQueryResponse, 200 | 400>,"),
        "{handlers}"
    );
    assert!(!handlers.contains("| number>"), "{handlers}");
}
