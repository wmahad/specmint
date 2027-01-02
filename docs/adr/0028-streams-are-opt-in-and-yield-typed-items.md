# Streams are opt-in and yield typed items

`plugins.client.streaming: true` makes an operation that answers with `text/event-stream`, `application/x-ndjson` or `application/jsonl` return an async generator of typed items. kubb v5's `plugin-fetch` always streams server-sent events and has no JSON Lines. We made it an option because it changes what such a function returns today, and off it leaves every file as it was, with a warning that names the option.

## Consequences

- The result keeps its shape: `status`, `headers` and the rest, with the generator as both `data` and `stream`, as in kubb. `returnType: "data"` resolves to the generator. An error status rejects or returns `error` like any other call, and then `stream` is `undefined`.
- An operation streams when its one success content type is a streaming one. With JSON beside it, it stays the normal call, as in kubb, since the caller could not know which one arrives; the run warns. Hooks skip both kinds (ADR 0023).
- The content schema describes one item. If it is an array, its items do. OpenAPI 3.2's `itemSchema` is not read.
- A server-sent event is `{ event, data, id, retry }` with the schema as `data`. The schema describes the whole event instead when it has `event` or `data` and nothing outside those four keys. kubb asks only for one of the keys, which mistypes a payload that has an `event` property of its own.
- `data` is text where the spec types it as a string and JSON otherwise, by event name when the members of a union differ. Where the spec does not say, it is JSON if it parses, else text. Data that must be JSON and is not rejects the loop, so a closing marker such as `[DONE]` is passed as the call's `terminator`, as in kubb.
- Events follow the WHATWG rules, so an event the stream ends in the middle of is dropped. JSON Lines keep a last line without a newline.
- Aborting rejects the loop with the signal's reason. That, an error and leaving the loop each cancel the body and release its reader. There is no reconnecting: each event carries the last `id`, to send as `Last-Event-ID` on a new call.
- Validation and `Date` or `bigint` conversion run on each item, and an invalid one rejects the loop. Only an item that is a `$ref` is validated, as zod writes no schema for an inline one; the run warns.
- The axios transport asks for a stream through axios's fetch adapter. `importPath` replaces the runtime that reads streams, so the two together are a config error.
