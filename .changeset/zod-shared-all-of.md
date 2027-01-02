---
"specmint": patch
---

Types, zod schemas and factories agree on schemas that mix types with keywords for objects:

- `allOf: [Pet, { required: [name] }]` makes `name` required, where zod accepted a missing one.
- A string, number, enum or array beside `{ required }` or `{ additionalProperties }` in an `allOf` keeps its own type and schema, where zod rejected every value.
- A written `type` wins over keywords for another type: `{ type: string, required: [a] }` and `{ type: integer, minLength: 2 }` are `string` and `number` instead of `unknown`.
- When a required property leads back to its own `allOf`, `required` is checked only some levels deep, and a note says so.

Generating no longer takes exponentially long when an `allOf` or `oneOf` reaches the same schema by more than one path, and a recursive union that refers to itself through an alias no longer crashes the zod plugin.
