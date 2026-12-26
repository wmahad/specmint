# Output passes run in core, and dry runs compare through recorded hashes

A run that writes files then runs the output passes, in this order and each only when set: `output.format`, `output.lint`, then each `output.postGenerate` command. Core runs them, so the Rust CLI and the npm CLI behave the same. The option values, tool arguments and auto order follow kubb v5:

| Option | Values (default `false`) | Command |
|---|---|---|
| `format` | `"auto"`, `"prettier"`, `"biome"`, `"oxfmt"`, `"bun"`, `false` | `prettier --ignore-unknown --write <out>`, `biome format --write <out>`, `oxfmt <out>`, `bun fmt --no-script --ignore-path=.prettierignore <out>` |
| `lint` | `"auto"`, `"eslint"`, `"biome"`, `"oxlint"`, `"bun"`, `false` | `eslint <out> --fix`, `biome lint --fix <out>`, `oxlint --fix --no-ignore <out>`, `bun lint --fix --no-script --no-ignore <out>` |
| `postGenerate` | a list of `"command"` or `{ name?, command }` | split into words on whitespace, with `'…'` and `"…"` grouping, and run without a shell, as kubb's `tokenize` does |

Every command runs from the project root (`root`, else the config's folder) with `<out>` relative to it. A tool or command is looked up in `node_modules/.bin` in the root and each folder above it, then on the `PATH`, which also goes first in the command's own `PATH`, as tinyexec gives kubb. We chose spawning the project's own binaries over `npx` or `pnpm exec`, which can download a tool the project never installed and need a package manager we would have to guess. A named tool that isn't found fails the run and says where it looked. A command that exits non-zero fails the run with its stdout and stderr, and the run hash is not recorded, so the next run generates again instead of skipping.

`"auto"` picks the first tool, in kubb's order (format: oxfmt, biome, prettier; lint: oxlint, biome, eslint), that the project uses: a config file for it (`.oxfmtrc.json`/`.jsonc`, `oxfmt.config.*`; `biome.json`/`.jsonc`; `.prettierrc*`, `prettier.config.*`; `.oxlintrc.json`, `oxlint.config.ts`; `eslint.config.*`, `.eslintrc*`) or a `dependencies`, `devDependencies`, `peerDependencies` or `optionalDependencies` entry (`@biomejs/biome` for biome) or `prettier` or `eslintConfig` key in a `package.json`, in the root or a folder above it up to the first one holding `.git`. kubb's `auto` takes the first tool that answers `--version` on the `PATH`, which picks a globally installed prettier for a project that formats with biome, against the issue's "the one the project uses". When the project uses none, or uses one that isn't installed, the run warns and leaves the files as written. `bun` is never picked by `auto`, as in kubb.

`--dry-run` loads the spec, runs the plugins and reports each file it would write as created, changed or unchanged, and each file `output.clean` would remove, without writing anything: no output, no cache, no run hash, and no output pass, since every pass writes. The report lists the passes it did not run. A run records, beside the run hash, a SHA-256 of each file as the plugins produced it and as it is on disk after the passes. A dry run calls a file unchanged when both match, or when the file's bytes equal what the plugins produced, so formatted output reads as unchanged where a byte comparison would call every file changed. When the run hash, the outputs and their recorded hashes all match, a dry run is skipped as a run is and lists every file as unchanged. A run is now also skipped only when every output still has the bytes it recorded, so a hand-edited generated file is written again. In watch mode, `--dry-run` makes every run a dry run.

`--reporter json` prints one line of JSON per run on stdout, and nothing else there: the files with their status, the spec problems, plugin and pass warnings, notes (ADR 0018) and the passes. A failed run prints `status: "error"` and its message, and still exits 1. Its shape is `packages/specmint/src/generated/report.schema.json`, generated from the Rust types and checked by a test. A field is never removed or renamed without raising `version`.

## Consequences

- Formatters skip what their ignore files ignore; prettier and oxfmt read `.gitignore`, so a gitignored output folder is left unformatted unless their config says otherwise.
- `postGenerate` has no shell: `&&`, pipes, globs and variables are passed as words. Use `sh -c "…"` or a package script for those.
- The npm CLI runs the passes in the native addon, which blocks Node's event loop while a tool runs; nothing else runs during generate.
- A remote spec fetched by a dry run is not cached, so the next run fetches it again.
