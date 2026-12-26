---
"specmint": minor
---

The zod plugin takes kubb v5's `mini`, `compile` and `typeGuards` options. `mini: true` writes zod/mini's functional forms and imports `zod/mini`, as `importPath: "zod/mini"` already did; with `importPath: "zod"` it is a config error, since `zod` lacks `z.catchall` and `z.extend`. `compile: true`, or `{ strict: true }`, wraps each schema and operation schema in `z.compile(...)` for Zod 4.5's fast path and writes each schema after the schemas it refers to, reading them directly instead of through `z.lazy`. Schemas Zod cannot compile, recursive ones, ones that coerce at the top, `z.xor` unions and objects with a `__proto__` property, are left uncompiled and listed in a warning, so strict compiling never throws when the module loads. `typeGuards: true`, or `{ is, assert }`, adds `isPet` and `assertPet` beside each component schema, through Zod 4.6's `validate`, narrowing to the schema's input type, or to the declared type of a recursive schema that is annotated with one.

Two fixes in every zod mode: a discriminated union whose members share a tag, which threw `Duplicate discriminator value` on every parse, is now a plain union with a warning, and a union member that is an alias of another schema no longer calls `.strict()` or `.extend()` on a `z.lazy`, which has neither.
