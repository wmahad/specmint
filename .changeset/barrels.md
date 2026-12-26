---
"specmint": minor
---

`output.barrel: { type: "named" | "all" }` writes an `index.ts` at the output root that re-exports every plugin, so an app imports everything from one place, and each plugin's `output.barrel` (`{ type, nested?, namespace? }` or `false`) sets its own folder barrels. `named` barrels split `export` and `export type`, so they compile under `verbatimModuleSyntax` and `isolatedModules`. A name two files export, a file that exports nothing and a default export are reported, and the first export of a name is kept. The client's barrel now lists the runtime's exports by name, and reactQuery hooks import client functions from their own files, so they work with `client.output.barrel: false`.
