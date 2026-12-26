---
"specmint": minor
---

`output.format` (`"auto"`, `"prettier"`, `"biome"`, `"oxfmt"`, `"bun"`) and `output.lint` (`"auto"`, `"eslint"`, `"biome"`, `"oxlint"`, `"bun"`) format and lint the written files with the project's own tools, and `output.postGenerate` runs shell commands after them, as in kubb v5. `"auto"` picks the first tool the project's config files or `package.json` name, in kubb's order, and warns when there is none. A failing tool or command fails the run with its output. `--dry-run` lists the files a run would create, change or remove without writing anything or running those passes, and `--reporter json` prints one JSON report per run for CI, described by `report.schema.json`. A run is now skipped only when the generated files still have the bytes it wrote, so a hand-edited generated file is written again.
