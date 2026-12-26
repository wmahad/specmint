---
"specmint": minor
---

An array whose `items` allow `null` (`nullable: true`, `x-nullable: true` in Swagger 2.0, `"null"` in a `type` list, or a `oneOf`/`anyOf` member that allows `null`) is reported as a note at the items, in `generate` and `validate` alike, suggesting the array itself be made nullable if that was meant. It never fails `"strict"` or changes `validate`'s exit code, and the generated types are unchanged. Items that are a `$ref` to a nullable schema are not reported.
