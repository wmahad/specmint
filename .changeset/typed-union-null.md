---
"specmint": patch
---

A `oneOf` or `anyOf` with another keyword beside it, such as `type: object`, is no longer nullable unless the spec says so. `{ type: object, oneOf: [Cat, Dog] }` was typed `Cat | Dog | null`, its zod schema accepted `null`, and it is now `Cat | Dog`, as without the `type`.
