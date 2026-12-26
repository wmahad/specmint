# Specs are read through openapiv3, and what validation finds is a spec problem or a note

specmint parses specs with the `openapiv3` crate, which models OpenAPI 3.0. Real specs tagged `openapi: 3.0.3` still use 3.1 features, so those are rewritten into 3.0 shapes before deserializing: `const` becomes `enum: [value]` plus `x-const: true` (openapiv3 drops bare `const`), `type: [T, "null"]` becomes `type: T` with `nullable: true`, and `type: null` is read as a null primitive. A `$ref` callback at operation level is not supported by openapiv3 and fails the parse with an error naming where it is.

A Swagger 2.0 document (`swagger: "2.0"`) is converted to an OpenAPI 3.0 document first, the way kubb v5 runs swagger2openapi, and then read like any other: the Swagger Petstore parses to the same model as swagger2openapi's output. A shared response used by an operation whose `produces` differs from the document's is inlined with the operation's types, and `x-nullable` beside a `$ref` becomes `allOf` with `nullable: true`. What has no 3.0 form (a `tsv` collection format, `multi` outside a query or form, a file parameter outside `formData`, a second body parameter, an example for a media type the response doesn't produce, a field Swagger 2.0 doesn't define on the document, a path item, an operation, a parameter, an items object, a response, a header or a security scheme, a section of the wrong shape) is reported as a spec problem or note, never dropped silently; a `swagger` version other than 2.0 is a spec problem, and an unquoted YAML `2.0` is accepted.

Every finding about a converted document names a location in the 2.0 document: the conversion records where each converted part came from, and findings on the converted model (discriminators, inheritance, naming collisions, a document that doesn't deserialize) are looked up there, while `$ref`s are checked on the 2.0 document itself. openapiv3 reads `paths` in one piece, so a deserialize error inside an operation is reported at `paths`, as it is for a 3.0 document.

Validation runs on the typed model (duplicate operation ids, path-parameter mismatches, a version other than 3.0.x), except for `$ref`s, which are checked on the document as the author wrote it, before the 3.0 rewrites, as kubb's parser does. Every `$ref` in the document is either resolved or reported, at one of two severities:

| Finding | Severity |
|---|---|
| A duplicate operationId, a path template without a path parameter, a version other than 3.0.x (or 2.0 for `swagger`), a Swagger 2.0 construct that is invalid where it is | spec problem |
| A Swagger 2.0 construct that is valid but has no OpenAPI 3.0 form | note |
| A security requirement naming a scheme `components.securitySchemes` does not declare | spec problem |
| Further entries in a path's or operation's `servers`, of which only the first is used | note |
| Two declarations that would share a name in an output file (ADR 0003), using the naming of the plugins on in the config, or every plugin's default naming without one | spec problem |
| A local `$ref` in a reference position, to any component kind or as a deep JSON pointer, that points at nothing | spec problem |
| A `$ref` inside literal data (`example`, `examples.<name>.value`, a JSON Schema `examples` array, `default`, `enum`, `const`), including such data nested inside an `x-*` extension, whether or not it resolves | note |
| A `$ref` inside an `x-*` extension that doesn't resolve | note |
| A `$ref` to another document, in a reference position or an extension | note |
| An array's `items` that allow `null` as written there (`nullable: true`, `x-nullable: true` in Swagger 2.0, `"null"` in a `type` list, `null` among other values in an `enum`, a `oneOf`/`anyOf` member that allows `null`, or an `allOf` whose members all do), which usually meant the array itself can be null; items that are a `$ref` to a nullable schema are not, since that schema declares it | note |

A spec problem is something wrong that specmint can still read. By default generate reports it as a warning and still generates, because a spec you don't own is often a little broken and the output is still useful. `adapter.validate` picks the behaviour: `true` (default) warns, `false` skips the checks, and `"strict"` fails the run before any plugin runs. `specmint validate [input]` runs the same checks without generating, reports each spec problem as an error and exits 1 when it finds any. When it has a config, it also loads the plugins from it and prints their warnings (ADR 0002), so it shows what generate would: spec problems, then plugin warnings, then notes, from the same findings list. A plugin warning never changes its exit code. Without a config there are no plugins, so no plugin warnings.

A note is something the author probably wants to know that isn't wrong: OpenAPI treats a `$ref` in literal data as a value, extensions are free-form, specmint reads only one document, and nullable items are valid even when the author meant a nullable array, so the types keep `(T | null)[]` as written. A note is printed with its location in generate and `specmint validate`, in the Rust and npm CLIs alike, and is hidden by `-l silent`. It never fails `"strict"` and never changes `specmint validate`'s exit code.

This follows kubb v5, where the OAS adapter's `validate` reports spec problems as warnings without stopping the build and `kubb validate <input>` is the check that fails. We differ in three ways: validation is on by default (kubb's is off, because its meta-schema check is slow on large specs; ours is cheap), `"strict"` exists so a CI run can refuse a broken spec without a second command, and a `$ref` in data or an extension is a note, where kubb follows it as a reference and fails on a payload that was never meant to resolve. A check that would be wrong as an error is reported at a lower severity, never dropped.

## Consequences

- Specs are not validated against the official OpenAPI meta-schema, which would reject 3.0.3-tagged specs that use `const`.
- A `$ref` cannot carry `nullable` itself, so a nullable ref is wrapped to keep `| null`.
- A numeric `exclusiveMinimum`/`exclusiveMaximum` (the 3.1 form) is rewritten to the 3.0 form, `minimum`/`maximum` plus `exclusiveMinimum: true`, when it is the tighter bound, and dropped when the inclusive bound is tighter. Only specs labelled 3.0.x reach the rewrite, because validation rejects a document labelled `openapi: 3.1.x`.
- A spec with an unresolved `$ref` generates TypeScript that names a type nobody declares; the warning says where that came from. A spec that can't be parsed at all is still an error.
- Reports carry spec problems and notes apart (`problems` and `notes`), so a caller can't count a note as a failure by accident.
