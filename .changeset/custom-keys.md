---
"specmint": patch
---

The reactQuery plugin takes `queryKey` and `mutationKey`, each `{ preset, prefix, template }`, to change the keys it writes: `preset: "operationId"` keys by operation id instead of by url, `prefix` adds entries in front, and `template` places the default entries with `"{default}"`. The default keys are unchanged.
