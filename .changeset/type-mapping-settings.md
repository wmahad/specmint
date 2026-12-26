---
"specmint": minor
---

New `adapter` options from kubb v5's OAS adapter, applied by every plugin: `dateType` (`string`, `date`), `integerType` (`number`, `bigint`), `unknownType` and `emptySchemaType` (`any`, `unknown`), `contentType`, `enums` (`inline`, `root`), `pathParamsCasing` (`camelcase`) and `server: { index, variables }`. With `dateType: "date"` or `integerType: "bigint"` zod coerces, factories return `Date` and `bigint`, handlers and request bodies send exact JSON numbers, and the client revives response values, so the types hold at runtime. The chosen server's URL becomes the client's and handlers' default base URL. `integerType` defaults to `number`, where kubb defaults to `bigint`. A client `bigint` in a JSON body is now sent as a JSON number instead of a string where the engine has `JSON.rawJSON`.

**Breaking:** schemas with no type (`{}`, `additionalProperties: true`, a response or body without a schema) are now `unknown` instead of `any`, in types and zod schemas. Set `adapter.unknownType: "any"` to keep the old output.

An inline JSON body or response that is the same schema as the component whose name it would take (`ListPetsBody`) now uses that component in every plugin, with a note, instead of being renamed to `ListPetsBody_2`. Other name collisions are still spec problems. With `adapter.validate: false` a rename is now printed as a note instead of happening silently, and a repeated operationId prints one note for all its renames. Operations without an operationId whose method and path give the same one are now reported too.
