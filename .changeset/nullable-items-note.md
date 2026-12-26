---
"specmint": minor
---

An array whose `items` allow `null` (`nullable: true`, `x-nullable: true` in Swagger 2.0, `"null"` in a `type` list, `null` among other values in an `enum`, a `oneOf`/`anyOf` member that allows `null`, or an `allOf` whose members all do) is reported as a note at the items, in `generate` and `validate` alike, suggesting the array itself be made nullable if that was meant. It never fails `"strict"` or changes `validate`'s exit code, and the generated types are unchanged. Items that can only be null (`type: ["null"]`) and items that are a `$ref` to a nullable schema are not reported.

A schema whose `type` list holds several types (`[string, integer, "null"]`), one type or only `"null"` now loads instead of failing the run. Several types become a union in which each type keeps its own keywords.

Example data, defaults and extensions that look like a schema (`const`, a `type` list, a numeric `exclusiveMinimum`) are no longer rewritten, so mocks return them as written. A schema with a property named `const` loads instead of failing the run.

Validation reads more of the spec correctly: a shared response whose name starts with `x-` is checked like any other, so a broken `$ref` in it is a spec problem instead of a note, while an `x-*` entry among `paths` or an operation's `responses` is an extension and its content is not checked as a schema. A link's `parameters` and `requestBody` are literal values, so a `$ref` in them is a note.
