---
"specmint": minor
---

A plugin's `output.path` can be absolute: imports and barrels are now the ones the equivalent relative path gives, inside and outside the output folder. Before, imports from and to the file did not resolve, and the barrel of `client` or `reactQuery` was written to a copy of the absolute path inside the output folder. That misplaced folder is not removed unless `output.clean` is on.

A `ts`, `zod`, `faker` or `msw` `output.path` that does not end in `.ts` is now a config error naming the option and the value. A path without an extension, such as `a/types`, wrote a file its importers could not find. **This also stops a path ending in `.mts`, which worked with the default `output.extension`**; rename the file to end in `.ts`.
