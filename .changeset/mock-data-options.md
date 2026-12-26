---
"specmint": minor
---

Faker factories take kubb v5's `regexGenerator` (`faker` or `randexp`), `dateParser` (`faker`, `dayjs` or `moment`) and `typeMode` (`inferred`, the default, or `schema`) options, and `seed` also takes an array. Factories now take their overrides as `data?: Partial<T>` (generic in `inferred` mode, so the result shows the overrides' types) instead of a `DeepPartial<T>` that a shallow merge could not honour; pass nested objects whole. Array and scalar factories take the whole value, and a scalar factory returns `null` when passed `null`. A pattern the chosen generator can't produce is a warning with its location. MSW handlers return a response's spec example before faker or given data, set the response headers the spec has examples for, and send each body by its media type (`HttpResponse.text`, `.xml`, `.html`, or `new HttpResponse` for binary) instead of always as JSON; an example that doesn't match its schema, and a header without an example, are warnings.
