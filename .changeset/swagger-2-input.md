---
"specmint": minor
---

Swagger 2.0 specs are accepted as `input`. They are converted to OpenAPI 3.0 before parsing, as kubb does with swagger2openapi, so every plugin generates the same output as for the converted spec. Anything with no OpenAPI 3.0 form is reported as a spec problem or note at its Swagger location.
