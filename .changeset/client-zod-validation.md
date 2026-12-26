---
"specmint": minor
---

The zod plugin writes schemas for each operation, named after its types as in kubb v5: one per parameter (`listPetsQueryLimitSchema`), per parameter group (`listPetsPathSchema`, `listPetsQuerySchema`, `listPetsHeadersSchema`, `listPetsCookiesSchema`), per response status and content type (`listPetsStatus200Schema`, `listPetsStatus200JsonSchema`), per status's response headers, the success and error responses (`listPetsResponseSchema`, `listPetsErrorSchema`) and the request body (`addPetBodySchema`). A text or binary body is a string or `Blob` schema, as the client reads and sends it, and a request body drops read-only properties when its type does. The client plugin's `validator: "zod"`, or per part `{ request, params, response }`, checks a call's body and parameters before anything is sent and the response against its status's schema, throwing a `ValidationError` with each issue's path and message, or returning it as the result's `error` when the call does not throw. `validator` without the zod plugin is a config error.

Request schemas never coerce: with `zod.coercion`, a component that would is also written uncoerced, as `petRequestSchema`. A required body that is left out is rejected, and a status with several content types is checked by the response's `Content-Type`.

The ts type of a status whose body the client reads as text, such as an object schema under `application/xml` or `text/*`, is now `string` rather than the schema's type, and the faker factories and msw handlers for it follow.

Likewise a binary response is now typed `Blob`, and a status with several content types is typed as the union of them, such as `Pet | string` for JSON and XML.
