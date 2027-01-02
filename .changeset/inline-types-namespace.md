---
"specmint": minor
---

With `plugins.ts.operations: "inline"`, generated files import schema types through a namespace, `import type * as types from '../types'`, and write `types.Pet`. Schemas named like something those files use, such as `Options`, `Error` or `HttpResponse`, no longer break them.

**Update your imports:** schemas that got a `_2` suffix only because of such a name go back to the spec's name. `Blob` and `Record` keep the suffix. Output with the default `operations` is unchanged.
