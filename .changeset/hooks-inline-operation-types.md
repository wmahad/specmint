---
"specmint": patch
---

reactQuery hooks compile with `plugins.ts.operations: "inline"`: each hook file now declares the operation types it uses instead of importing them from `types.ts`, which does not export them.
