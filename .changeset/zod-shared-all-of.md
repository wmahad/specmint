---
"specmint": patch
---

Generating zod schemas no longer takes exponentially long when an `allOf` reaches the same schema by more than one path, and neither does checking the page params of an infinite query against such a response. A recursive union that refers to itself through an alias, such as `Alias: { allOf: [{ $ref: Node }] }`, no longer crashes the zod plugin. Output is otherwise unchanged.
