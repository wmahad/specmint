use std::collections::BTreeMap;

use serde_json::json;
use specmint::plugin::{Plugin, PluginContext, naming_for};
use specmint::testing::{config, files, spec};
use specmint_plugin_client::ClientPlugin;

fn operation(content: &str) -> String {
    format!(
        r##"
openapi: 3.0.3
info: {{ title: t, version: "1" }}
paths:
  /watch:
    get:
      operationId: watch
      responses:
        "200":
          description: ok
          content: {content}
components:
  schemas:
    Pet: {{ type: object, properties: {{ id: {{ type: integer }} }} }}
    Named: {{ type: object, properties: {{ event: {{ type: string }}, data: {{ $ref: "#/components/schemas/Pet" }} }} }}
    Notice: {{ type: object, properties: {{ id: {{ type: string }}, retry: {{ type: integer }} }} }}
    Log: {{ type: object, properties: {{ event: {{ type: string }}, message: {{ type: string }} }} }}
"##
    )
}

fn events(schema: &str) -> String {
    operation(&format!("{{ text/event-stream: {{ schema: {schema} }} }}"))
}

fn generate(yaml: &str, client: serde_json::Value) -> BTreeMap<String, String> {
    files(
        &[&ClientPlugin],
        &spec(yaml),
        &config(json!({ "plugins": { "ts": true, "zod": true, "client": client } })),
    )
}

fn streamed(yaml: &str) -> String {
    generate(yaml, json!({ "streaming": true }))["clients/watch.ts"].clone()
}

fn warnings(yaml: &str, client: serde_json::Value) -> Vec<String> {
    let config = config(json!({ "plugins": { "ts": true, "zod": true, "client": client } }));
    let spec = spec(yaml);
    let naming = naming_for([&ClientPlugin as &dyn Plugin], &config, &spec).unwrap();
    let ctx = PluginContext {
        config: &config,
        naming: &naming,
        spec: &spec,
    };
    ClientPlugin.warnings(&ctx, &["ts", "client"]).unwrap()
}

const PET: &str = r##"{ $ref: "#/components/schemas/Pet" }"##;

#[test]
fn a_streaming_operation_returns_a_stream_of_typed_events() {
    let file = streamed(&events(PET));
    assert!(
        file.contains("export type WatchStreamItem = ServerSentEvent<Pet>;"),
        "{file}"
    );
    assert!(
        file.contains(
            "  const { client: apiClient = client, terminator, ...config } = options;

  return withUnwrap<StreamResult<WatchStreamItem, WatchResponses, ThrowOnError>>(
    toStream<WatchStreamItem, WatchResponses, ThrowOnError>(
      apiClient<WatchResponses, ThrowOnError>({
        method: 'GET',
        url: '/watch',
        ...config,
        mediaTypes: { ...config.mediaTypes, ...streamMediaTypes },
        throwOnError: resolveThrowOnError(config.throwOnError, true),
      }),
      { format: 'events', typed: 'data', data: 'json', terminator, signal: config.signal },
    ),
  );
}
"
        ),
        "{file}"
    );
}

#[test]
fn an_item_is_an_event_only_when_every_key_is_an_event_field() {
    for (schema, item, settings) in [
        (
            r##"{ $ref: "#/components/schemas/Named" }"##,
            "TypedEvent<Named>",
            "typed: 'event', data: 'json'",
        ),
        (
            r##"{ $ref: "#/components/schemas/Notice" }"##,
            "ServerSentEvent<Notice>",
            "typed: 'data', data: 'json'",
        ),
        (
            r##"{ $ref: "#/components/schemas/Log" }"##,
            "ServerSentEvent<Log>",
            "typed: 'data', data: 'json'",
        ),
        (
            r##"{ type: array, items: { $ref: "#/components/schemas/Named" } }"##,
            "TypedEvent<Named>",
            "typed: 'event', data: 'json'",
        ),
        (
            "{ type: string }",
            "ServerSentEvent<string>",
            "typed: 'data', data: 'text'",
        ),
        (
            r##"{ anyOf: [{ type: string }, { $ref: "#/components/schemas/Pet" }] }"##,
            "ServerSentEvent<string | Pet>",
            "typed: 'data', data: 'auto'",
        ),
    ] {
        let file = streamed(&events(schema));
        assert!(
            file.contains(&format!("export type WatchStreamItem = {item};")),
            "{file}"
        );
        assert!(file.contains(settings), "{file}");
    }
}

#[test]
fn json_lines_yield_the_items_and_take_no_terminator() {
    for media_type in ["application/x-ndjson", "application/jsonl"] {
        let file = streamed(&operation(&format!(
            "{{ {media_type}: {{ schema: {PET} }} }}"
        )));
        assert!(
            file.contains("export type WatchStreamItem = Pet;"),
            "{file}"
        );
        assert!(file.contains("{ format: 'jsonLines', signal: config.signal }"));
        assert!(!file.contains("terminator"), "{file}");
    }
}

#[test]
fn only_an_operation_with_one_success_content_type_streams() {
    let mixed = operation(&format!(
        "{{ application/json: {{ schema: {PET} }}, text/event-stream: {{ schema: {PET} }} }}"
    ));
    let on = generate(&mixed, json!({ "streaming": true }));
    let off = generate(&mixed, json!({}));
    assert_eq!(on["clients/watch.ts"], off["clients/watch.ts"]);
    assert_eq!(
        warnings(&mixed, json!({ "streaming": true })),
        [
            "watch can answer with text/event-stream or another success content type, so the client writes it as a call that reads the whole body, not as a stream"
        ]
    );
}

#[test]
fn without_the_option_nothing_streams_and_the_run_names_the_option() {
    let yaml = events(PET);
    for transport in ["fetch", "axios"] {
        let files = generate(&yaml, json!({ "transport": transport }));
        assert!(!files.contains_key(".specmint/streams.ts"));
        assert!(!files["clients/watch.ts"].contains("toStream"));
        assert!(files.values().all(|contents| !contents.contains("{{")));
        assert!(
            files[".specmint/transport.ts"].contains("responseType: 'arraybuffer'")
                == (transport == "axios")
        );
    }
    assert_eq!(
        warnings(&yaml, json!({})),
        [
            "watch streams its response as text/event-stream, which the client reads whole once the stream ends; set plugins.client.streaming to read it item by item"
        ]
    );
    assert!(warnings(&yaml, json!({ "streaming": true })).is_empty());
}

#[test]
fn items_written_inline_are_not_validated_and_the_run_says_so() {
    let client = json!({ "streaming": true, "validator": "zod" });
    let named = events(PET);
    assert!(generate(&named, client.clone())["clients/watch.ts"].contains("schema: petSchema"));
    assert!(warnings(&named, client.clone()).is_empty());
    let inline = events("{ type: object, properties: { id: { type: integer } } }");
    assert!(!generate(&inline, client.clone())["clients/watch.ts"].contains("schema:"));
    assert_eq!(
        warnings(&inline, client),
        [
            "the items watch streams are not validated, since their schema is written inline; move it to components.schemas"
        ]
    );
}

#[test]
fn a_schema_named_like_the_stream_runtime_is_numbered_in_files_that_stream() {
    let yaml = events(r##"{ $ref: "#/components/schemas/ServerSentEvent" }"##)
        + "    ServerSentEvent: { type: object, properties: { id: { type: integer } } }\n";
    assert!(
        streamed(&yaml)
            .contains("export type WatchStreamItem = ServerSentEvent<ServerSentEvent_2>;"),
    );
}

#[test]
fn methods_that_stream_the_same_schema_share_its_import() {
    let path = format!(
        "  /again:\n    get: {{ operationId: again, responses: {{ \"200\": {{ description: ok, content: {{ text/event-stream: {{ schema: {PET} }} }} }} }} }}\n"
    );
    let yaml = events(PET).replace("components:", &format!("{path}components:"));
    let client = json!({ "streaming": true, "sdk": { "mode": "flat" } });
    let file = &generate(&yaml, client)["clients/sdk.ts"];
    assert!(file.contains("export type AgainStreamItem = ServerSentEvent<Pet>;"));
    assert!(file.contains("export type WatchStreamItem = ServerSentEvent<Pet>;"));
}

#[test]
fn a_head_request_neither_streams_nor_warns() {
    let yaml = events(PET).replace("    get:", "    head:");
    assert!(!streamed(&yaml).contains("toStream"));
    assert!(warnings(&yaml, json!({ "streaming": true })).is_empty());
    assert!(warnings(&yaml, json!({})).is_empty());
}

#[test]
fn a_response_union_written_inline_gets_an_exported_reviver() {
    let yaml = operation(&format!(
        "{{ application/json: {{ schema: {{ oneOf: [{PET}, {{ type: string, format: date-time }}] }} }} }}"
    ))
    .replace("type: integer } } }", "type: string, format: date-time } } }");
    let files = files(
        &[&ClientPlugin],
        &spec(&yaml),
        &config(
            json!({ "adapter": { "dateType": "date" }, "plugins": { "ts": true, "client": true } }),
        ),
    );
    assert!(files["clients/watch.ts"].contains("specmintRevivers.union0(data)"));
    assert!(files[".specmint/revivers.ts"].contains("export function union0("));
}

#[test]
fn streaming_over_a_client_of_your_own_is_a_config_error() {
    let config = config(
        json!({ "plugins": { "ts": true, "client": { "streaming": true, "importPath": "./client" } } }),
    );
    assert_eq!(
        ClientPlugin.check_options(&config).unwrap_err().to_string(),
        "config: plugins.client.streaming reads streams through the bundled runtime, which plugins.client.importPath replaces; remove one of them"
    );
}
