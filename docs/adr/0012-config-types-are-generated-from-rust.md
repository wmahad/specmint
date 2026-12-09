# Config types are generated from Rust

The TypeScript types for `specmint.config.ts` come from the Rust config types, so they can't drift from what core accepts. The Rust types derive a JSON Schema (schemars follows their serde attributes: camelCase names, defaults make a field optional, unknown fields are refused), `specmint-plugins` assembles one schema with each plugin as `boolean | options`, and json-schema-to-typescript turns it into `src/generated/config.ts`. Both files are checked in, and a Rust test and a CI step fail when either is out of date. We chose a JSON Schema over generating TypeScript straight from Rust (ts-rs) because ts-rs makes every defaulted field required and every `u64` a `bigint`.

## Consequences

- Each plugin describes its own options through `Plugin::options_schema`; core describes `plugins` only as an object.
- Plugin dependencies can't be expressed in a JSON Schema, so `defineConfig` repeats them as TypeScript types, with Rust's error messages word for word. `test/plugin-dependencies.json` holds one case per dependency; Rust, `tsc` and the CLI each run every case, and a Rust test fails when a plugin declares a dependency the table has no case for.
- A filter's `pattern` is the other hand-written exception: the JSON contract carries a string, but `defineConfig` also accepts a `RegExp`, which the npm CLI turns into a string before handing the config to core (ADR 0013). `src/config.mts` widens the generated `Filter` type for it.
- The type-level check sees only literal configs: a config built from variables or typed as `SpecmintConfig` first is checked when it runs, not in the editor.
