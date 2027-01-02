---
"specmint": minor
---

The zod plugin takes three of kubb v5's options:

- `mini: true` writes Zod Mini schemas and imports `zod/mini`.
- `compile: true`, or `{ strict: true }`, wraps schemas in `z.compile(...)` (Zod 4.5). Schemas Zod cannot compile are left as they are and named in a warning.
- `typeGuards: true`, or `{ is, assert }`, writes `isPet` and `assertPet` beside each schema (Zod 4.6).

Fixes, with or without these options:

- An `allOf` member without a type, such as `{ minimum: 1 }` or `{ description }`, no longer makes zod reject every value: its limits are written into the type beside it. A limit that cannot be written there is a note.
- `null` is allowed in an `allOf` only when every typed member allows it, or with `nullable: true` beside it.
- A schema with no type or properties, typed `unknown`, is `z.unknown()` instead of an object.
- A discriminated union whose members share a tag is a plain union with a warning. It threw on every parse.
- Deeply nested inline schemas no longer take exponentially long to generate.
- In a root barrel, the client runtime's functions win over a type guard or factory of the same name, with a warning.
