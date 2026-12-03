# Specs are read through openapiv3, with OpenAPI 3.1 features rewritten first

specmint parses specs with the `openapiv3` crate, which models OpenAPI 3.0. Real specs tagged `openapi: 3.0.3` still use 3.1 features, so those are rewritten into 3.0 shapes before deserializing: `const` becomes `enum: [value]` plus `x-const: true` (openapiv3 drops bare `const`), `type: [T, "null"]` becomes `type: T` with `nullable: true`, and `type: null` is read as a null primitive.

## Consequences

- Specs are not validated against the official OpenAPI meta-schema, which would reject 3.0.3-tagged specs that use `const`. Validation runs on the typed model instead (duplicate operation ids, unresolved local `$ref`s, path-parameter mismatches) and is on by default, so a broken spec fails before plugins write confusing TypeScript.
- Path-item parameters apply to every operation under the path; an operation parameter with the same name and location overrides one.
- A `$ref` cannot carry `nullable` itself, so a nullable ref is wrapped to keep `| null`.
