---
"specmint": minor
---

An array whose `items` allow `null` (`nullable: true`, `x-nullable: true` in Swagger 2.0, `"null"` in a `type` list, `null` among other values in an `enum`, a `oneOf`/`anyOf` member that allows `null`, or an `allOf` whose members all do) is reported as a note at the items, in `generate` and `validate` alike, suggesting the array itself be made nullable if that was meant. It never fails `"strict"` or changes `validate`'s exit code, and the generated types are unchanged. Items that are a `$ref` to a nullable schema are not reported.

An `x-*` entry among `paths` or `responses` is no longer checked as if it were a path or a response, so a `discriminator` inside one is not reported.
