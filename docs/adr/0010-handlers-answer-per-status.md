# Handlers answer per status

A handler gives tests one typed helper per response status instead of one generic response builder, so a test picks a status and gets the matching body type. kubb's handlers return one response and cast it.

## Consequences

- Handlers expose `handler.response[status]` and `handler.success` helpers and switch on the status with type guards instead of casts. A `default` response has no case: it serves every unlisted status, so the status type gains `number`. A response with no JSON schema echoes the caller's data, and an empty body still gets a status so handlers can answer with JSON.
- Each status helper is also exported as `<handler>Response<status>` (for example `listPetsHandlerResponse200`). These aliases are public API: kubb's msw plugin exports one function per status under the same names (`getPetByIdHandlerResponse200` in kubb-labs/plugins `examples/advanced/src/gen/msw/pet/getPetByIdHandler.ts`), so tests written against kubb keep their imports.
- The `handlers` array of every handler is opt-in (`handlers: true`), so apps import only the handlers they use. As in kubb v5's msw plugin, `handlers: true` also exports `createHandlers({ baseURL })`, and `handlers` is `createHandlers()`. Every handler takes `{ baseURL }` as its second argument, which replaces the configured `baseURL`.
- `parser` defaults to `data`, kubb's default: handlers return the data the test passes and import no factories, so the msw plugin needs faker only with `parser: "faker"`.
