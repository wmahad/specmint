---
"specmint": patch
---

A union keeps the `null` its schema allows:

- `properties` beside a `oneOf` or `anyOf`, with no `type`, no longer drop the `null` of a nullable member from types and zod schemas.
- A union with a `discriminator` and a nullable member has `| null` in its type, as its zod schema already did. That zod schema now checks the member's tag too, where it accepted any value, unless the member is recursive, and its factory type-checks.
- `properties` beside a `oneOf` or `anyOf` no longer apply to members that are not objects: `oneOf: [integer, Pet]` is `number | (Pet & { ... })`, also when the members are unions themselves, and its factory returns values its zod schema accepts. As in any other `oneOf`, the object members are strict in zod, so they now reject keys they do not declare.
- A new note when a `type` beside a union rules out the `null` a member allows, which the generated code accepts.
