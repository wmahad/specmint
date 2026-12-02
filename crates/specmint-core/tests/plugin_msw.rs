//! The msw plugin, run on a parsed spec in memory.

mod common;

use common::{TINY, config, one_file, one_file_with_defaults, spec};
use serde_json::json;

#[test]
fn writes_a_handler_per_operation() {
    let handlers = one_file(
        "msw",
        &spec(TINY),
        &config(json!({ "plugins": { "msw": { "parser": "faker", "base_url": "*" } } })),
    );

    assert!(handlers.contains("export function listPetsHandler("));
    assert!(handlers.contains("listPetsHandler.response ="));
    assert!(handlers.contains("listPetsHandler.success ="));
    assert!(handlers.contains("export const listPetsHandlerResponse200"));
    assert!(handlers.contains("switch (status)"));
    assert!(handlers.contains("isResolver("));
    // No handlers barrel by default — consumers import the handlers they need.
    assert!(!handlers.contains("export const handlers ="));
    assert!(!handlers.contains("generatedHandlers"));
    assert!(!handlers.contains("ResponseBuilders"));
    assert!(!handlers.contains("body as never"));
    assert!(handlers.contains("HttpResponse.json"));
    assert!(handlers.contains("createPetHandler("));
    // OpenAPI `{petId}` must become MSW `:petId` or parameterized routes never match.
    assert!(handlers.contains("http.get('*/pets/:petId'"));
    assert!(!handlers.contains("{petId}"));
    // Option bags only — do not treat API bodies with a `status` field as options.
    assert!(handlers.contains("keys.every((key) => key === 'status'"));
}

#[test]
fn the_handlers_barrel_is_opt_in() {
    let handlers = one_file(
        "msw",
        &spec(TINY),
        &config(json!({ "plugins": { "msw": { "parser": "data", "handlers_barrel": true } } })),
    );
    assert!(
        handlers.contains("export const handlers = ["),
        "handlers_barrel should emit Kubb-style array:\n{handlers}"
    );
    assert!(handlers.contains("listPetsHandler(),"));
}

#[test]
fn the_data_parser_imports_types_and_not_factories() {
    let handlers = one_file(
        "msw",
        &spec(TINY),
        &config(json!({ "plugins": { "msw": { "parser": "data" } } })),
    );
    assert!(!handlers.contains("./factories"), "{handlers}");
    assert!(handlers.contains("from './types'"), "{handlers}");
}

#[test]
fn handlers_for_a_default_response_are_valid_typescript() {
    let handlers = one_file_with_defaults(
        "msw",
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

    // `default` is not a status: any status goes, and it is not a switch case.
    assert!(
        handlers.contains("input?: HandlerInput<GetPetQueryResponse, 200 | 404 | number>,"),
        "{handlers}"
    );
    assert!(!handlers.contains("case default"), "{handlers}");
    assert!(!handlers.contains("[default]"), "{handlers}");
    // The default helper answers with a status the caller picks (500 if not).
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
    let handlers = one_file_with_defaults("msw", TINY);
    assert!(
        handlers.contains("input?: HandlerInput<ListPetsQueryResponse, 200 | 400>,"),
        "{handlers}"
    );
    assert!(!handlers.contains("| number>"), "{handlers}");
}
