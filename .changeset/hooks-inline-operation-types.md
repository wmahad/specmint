---
"specmint": patch
---

reactQuery hooks compile with `plugins.ts.operations: "inline"`: each hook file now declares the operation types it uses instead of importing them from `types.ts`, which does not export them.

A component schema named like something the hook files use themselves, such as `Error`, now gets a `_2` suffix with these settings, in `types.ts` and every file that uses it. The run warns about it, and with `validate: "strict"` it fails.
