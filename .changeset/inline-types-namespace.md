---
"specmint": minor
---

With `plugins.ts.operations: "inline"`, factories, handlers, client functions and hooks import the schema types through a namespace, `import type * as types from '../types'`, and write `types.Pet`. A schema can now have a name those files use themselves: with one named `Options` or `RequestResult` the client's files did not compile, and one named `HttpResponse` (msw), `Error` (hooks), `Partial` (faker) or, with hooks, `Options` was renamed in `types.ts`, with a warning that failed `adapter.validate: "strict"`. **Such names go back to what the spec says: `HttpResponse_2`, `Error_2`, `Options_2` and `RequestResult_2` are `HttpResponse`, `Error`, `Options` and `RequestResult` again**, so update your imports of them. Output with the default `operations` is unchanged.
