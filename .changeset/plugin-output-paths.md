---
"specmint": minor
---

A plugin's `output.path` can be absolute: imports and barrels are now the ones the equivalent relative path gives, inside and outside the output folder. Before, imports from and to the file did not resolve, and the barrel of `client` or `reactQuery` was written to a copy of the absolute path inside the output folder. That misplaced folder is not removed unless `output.clean` is on.

A `ts`, `zod`, `faker` or `msw` `output.path` that does not end in `.ts` or `.mts` is now a config error naming the option and the value. A path without an extension, such as `a/types`, wrote a file its importers could not find.

Imports of an `.mts` file resolve with every `output.extension`: with `.ts` they are written `./types.mts` instead of `./types.mts.ts`, and with `.js` `./types.mjs` instead of `./types.mts.js`. With the default extension they stay `./types.mts`. A relative zod `importPath` ending in `.mts` or `.mjs` follows the same rule.

A root barrel (`output.barrel`) now re-exports `.mts` files like `.ts` ones. Before, it left them out without a warning.

Two plugins that write the same file, such as `faker` and `msw` both at `mocks.ts`, are now a config error, also when one path is absolute and the other relative, or when they differ only in upper and lower case, which macOS and Windows treat as one file. The check counts every plugin that is on, also those that `--plugins` or `--mode` leave out, so two plugins that share a file are an error even if only one of them is ever run. Before, the run could succeed with the later plugin's file replacing the other's.

With a relative path that leaves the output folder, imports and barrels use the shortest spelling: `'../shared/types'` instead of `'./../shared/types'`, and `'../types'` instead of `'../../gen/types'`. Both resolve to the same file. An `all` barrel of a client outside the output folder no longer warns that specmint did not write the client runtime.
