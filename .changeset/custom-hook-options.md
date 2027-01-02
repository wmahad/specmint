---
"specmint": patch
---

The reactQuery plugin takes kubb v5's `customOptions: { importPath, name }`: every generated hook passes its options through your own hook, typed by a generated `HookOptions` map. The first run writes a starter file, which later runs never overwrite, also with `output.clean`. Existing output is unchanged.
