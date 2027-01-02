---
"specmint": patch
---

The reactQuery plugin takes kubb v5's `customOptions: { importPath, name }`: every generated hook passes its options through your own hook, typed by a generated `HookOptions` map. The first run writes a starter file, which later runs never overwrite; when the config no longer names it, `output.clean` keeps an edited one with a warning, unless the cache of earlier runs is gone. Existing output is unchanged.
