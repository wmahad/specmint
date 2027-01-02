---
"specmint": patch
---

Properties become required in types, zod schemas and factories when `required` names them from another part of an `allOf`: `{ allOf: [Pet], required: [name] }` and `{ allOf: [Pet, { type: object, required: [name] }] }` are now `Pet & { name: string }`.

In a `oneOf`, zod now rejects unknown keys in such a member, as it does for the other members.

Schemas, parameters and other components that are only `$ref`s to each other are a spec problem instead of a crash.
