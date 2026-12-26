---
"specmint": minor
---

`defineConfig` also takes an array of named configs, generated in one run (also in `specmint.config.json`), a function that receives the CLI options, or a promise of either. `import { createSpecmint } from "specmint"` runs generation from code: `await createSpecmint(config).build()` returns the files and the spec problems, plugin warnings and notes, and rejects with the message the CLI prints. A failing build rejects with a `BuildError` whose `result` holds what every config produced, and `safeBuild()` resolves with that result and its `errors` instead.

**Breaking:** the `.` export of "specmint" is now this API. The native binding's exports, such as `generate` and `validate`, are gone from "specmint".
