# Validation

Every run checks the spec and says where each finding is, such as `paths["/pets"].get.operationId`.

**Spec problems** are mistakes that can break the output:

- duplicate operation ids
- a local `$ref` to something that doesn't exist, or `$ref`s that only point at each other
- a path template with no matching path parameter
- a version other than OpenAPI 3.0 or Swagger 2.0, or Swagger that doesn't convert
- a discriminator that cannot work, such as a mapping to a missing schema
- an operation type name that is already taken

`adapter.validate` picks what they do:

| `validate` | |
| --- | --- |
| `true` (default) | Prints a warning and generates; the files may not compile |
| `"strict"` | Fails and writes nothing |
| `false` | Spec problems are not reported |

`specmint validate` exits 1 on any spec problem, so it fits in CI.

**Notes** point at something that is valid but may surprise you: a `$ref` inside example data, a `$ref` to another document (which specmint doesn't read), or array items that allow `null` where the array itself was probably meant. They never fail a run.

`-l silent` hides both when generating. The reasoning is in [ADR 0018](adr/0018-specs-are-read-through-openapiv3-and-findings-are-problems-or-notes.md).
