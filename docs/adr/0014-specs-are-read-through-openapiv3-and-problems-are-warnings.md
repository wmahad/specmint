# Specs are read through openapiv3, and spec problems are warnings

specmint parses specs with the `openapiv3` crate, which models OpenAPI 3.0. Real specs tagged `openapi: 3.0.3` still use 3.1 features, so those are rewritten into 3.0 shapes before deserializing: `const` becomes `enum: [value]` plus `x-const: true` (openapiv3 drops bare `const`), `type: [T, "null"]` becomes `type: T` with `nullable: true`, and `type: null` is read as a null primitive.

Validation runs on the typed model (duplicate operation ids, path-parameter mismatches, a version other than 3.0.x), except for `$ref`s: every local `$ref` in the document, to any component kind or as a deep JSON pointer, is resolved against the document as the author wrote it, before the 3.0 rewrites, as kubb's parser does, and one that points at nothing is a spec problem. Data values (`example`, `examples.<name>.value`, `default`, `enum`, `const`, and `x-*` extensions) are skipped, since a `$ref` there is payload, not a reference. A `$ref` callback at operation level is not supported by openapiv3 and fails the parse with an error naming where it is. Each spec problem names what is wrong and where in the spec it is, and by default generate reports it as a warning: the run still generates, because a spec you don't own is often a little broken and the output is still useful. `adapter.validate` picks the behaviour: `true` (default) warns, `false` skips the checks, and `"strict"` fails the run before any plugin runs. `specmint validate [input]` runs the same checks without generating and reports each spec problem as an error, exiting 1 when it finds any.

This follows kubb v5, where the OAS adapter's `validate` reports spec problems as warnings without stopping the build and `kubb validate <input>` is the check that fails. We differ in two ways: validation is on by default (kubb's is off, because its meta-schema check is slow on large specs; ours is cheap), and `"strict"` exists so a CI run can refuse a broken spec without a second command.

## Consequences

- Specs are not validated against the official OpenAPI meta-schema, which would reject 3.0.3-tagged specs that use `const`.
- A `$ref` cannot carry `nullable` itself, so a nullable ref is wrapped to keep `| null`.
- A numeric `exclusiveMinimum`/`exclusiveMaximum` (the 3.1 form) is rewritten to the 3.0 form, `minimum`/`maximum` plus `exclusiveMinimum: true`, when it is the tighter bound, and dropped when the inclusive bound is tighter. Only specs labelled 3.0.x reach the rewrite, because validation rejects a document labelled `openapi: 3.1.x`.
- A spec with an unresolved `$ref` generates TypeScript that names a type nobody declares; the warning says where that came from. A spec that can't be parsed at all is still an error.
