---
"specmint": minor
---

New `adapter` options from kubb v5's OAS adapter, applied by every plugin: `dateType` (`string`, `date`), `integerType` (`number`, `bigint`), `unknownType` and `emptySchemaType` (`any`, `unknown`), `contentType`, `enums` (`inline`, `root`), `pathParamsCasing` (`camelcase`) and `server: { index, variables }`. With `dateType: "date"` or `integerType: "bigint"` zod coerces, factories return `Date` and `bigint`, handlers and request bodies send exact JSON numbers, and the client revives response values, so the types hold at runtime. The chosen server's URL becomes the client's and handlers' default base URL. `integerType` defaults to `number`, where kubb defaults to `bigint`. A client `bigint` in a JSON body is now sent as a JSON number instead of a string where the engine has `JSON.rawJSON`.

**Breaking:** schemas with no type (`{}`, `additionalProperties: true`, a response or body without a schema) are now `unknown` instead of `any`, in types and zod schemas. Set `adapter.unknownType: "any"` to keep the old output.

Every rename to keep names apart is now a note, printed whatever `adapter.validate` says. It was a spec problem, so `"strict"` and `specmint validate` no longer fail on colliding names alone.
