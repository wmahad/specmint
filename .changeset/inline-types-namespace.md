---
"specmint": minor
---

With `plugins.ts.operations: "inline"`, factories, handlers, client functions and hooks import the schema types through a namespace, `import type * as types from '../types'`, and write `types.Pet`. A schema can now have a name those files use themselves: with one named `Options` or `RequestResult` the client's files did not compile, and one named `HttpResponse` (msw), `Error` (hooks), `Partial` (faker) or, with hooks, `Options` was renamed in `types.ts`, with a warning that failed `adapter.validate: "strict"`. **Every schema that got a `_2` suffix because of a name these files use goes back to the spec's name**, such as `HttpResponse`, `Error`, `Options`, `RequestResult`, `QueryKey`, `Promise` or `Partial`, so update your imports of the `_2` names. `Blob` and `Record` are still renamed, since `types.ts` uses those names itself. Output with the default `operations` is unchanged.
