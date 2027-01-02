---
"specmint": minor
---

Output paths:

- A plugin's `output.path` can be absolute. Imports and barrels are the ones the same relative path gives.
- Two plugins that write the same file are now a config error, also when the paths differ only in upper and lower case, and also when `--plugins` or `--mode` leaves one of them out. Before, the later file could replace the other.
- A `ts`, `zod`, `faker` or `msw` path that does not end in `.ts` or `.mts` is now a config error.
- Imports of `.mts` files resolve with every `output.extension`, and a root barrel re-exports them.
- Paths that leave the output folder are written in their shortest form, `'../shared/types'` instead of `'./../shared/types'`.
