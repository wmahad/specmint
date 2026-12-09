# Include and exclude filter the parsed spec

`include` and `exclude` are root config options, and core applies them to the parsed spec right after parsing, before any plugin runs. Plugins never see a filtered-out operation or schema, so none of them needs filter code and a new plugin gets filtering for free (ADR 0002). kubb v5 sets these options per plugin instead; we set them once because one filter for every plugin keeps the files consistent: the faker and msw plugins import the ts plugin's names, and a per-plugin filter could make one plugin's file import a type another plugin left out.

Schemas follow kubb v5's rules for mixing operation and `schemaName` entries, with one change: a schema that a kept operation or schema references is always kept, even when an `exclude` entry matches it, so a generated file never references a missing type.

## Consequences

- The skip-unchanged check hashes the filtered parsed spec, so changing a filter regenerates whenever it changes what is generated.
- The config JSON carries patterns as strings, compiled with Rust's `regex` crate. The npm CLI turns a JavaScript `RegExp` into its `source`, with its `i`, `m` and `s` flags written inline as `(?ims)`. JavaScript-only syntax such as lookaround fails the run and names the entry. Because a `RegExp` can't be expressed in the JSON Schema, the TypeScript `Filter` type is widened by hand, the second exception to ADR 0012.
- The Rust config calls the entry `Filter` and its `type` key `FilterType`, keeping kubb's user-facing `type`.
- kubb's `extension` filter type is left out, because the parsed spec doesn't keep `x-*` keys yet.
- An empty `include` means no include, where kubb would generate no operations.
