---
"specmint": patch
---

Fix client code that did not type-check with `dateType: "date"` or `integerType: "bigint"` when a response schema is an inline union with a `$ref` member: the function that converts it is now exported from `.specmint/revivers.ts`.
