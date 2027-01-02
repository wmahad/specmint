---
"specmint": patch
---

The reactQuery plugin takes kubb v5's `customOptions: { importPath, name }`: every generated hook passes its options through your own hook, typed by a generated `HookOptions` map. The first run writes a starter file, which later runs never overwrite; `output.clean` removes it only when the config no longer names it and you have not edited it. Existing output is unchanged.
