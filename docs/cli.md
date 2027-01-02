# CLI

```bash
pnpm specmint                          # generate
pnpm specmint ./openapi.yaml --force   # read this spec instead of the config's input
pnpm specmint validate                 # only check the spec
```

| Flag | |
| --- | --- |
| `-c, --config <path>` | Config file |
| `-w, --watch` | Generate again when the config or a local spec file changes |
| `--force` | Generate even when nothing changed, and fetch the spec again |
| `--dry-run` | List the files a run would create, change or remove, and write nothing |
| `--mode <mode>` | `full` (default), or `types` to skip `faker` and `msw` |
| `--plugins <names>` | Comma-separated plugins to run, whatever the config switches on |
| `--reporter <name>` | `text` (default), or `json` for one line of JSON per run |
| `--timings` | Print how long each stage took |
| `-l, --log-level <level>` | `silent`, `info` (default) or `debug` |

## Watch

`--watch` does not watch URL or git specs, or files your config imports. A failed run prints its error and keeps watching.

## JSON reports

The JSON is described by [`report.schema.json`](../packages/specmint/src/generated/report.schema.json), which you can import as `specmint/report.schema.json`.

## Validate

`specmint validate [input]` prints every [spec problem](validation.md) and exits 1 if there is one. It takes a file, URL or git input, or reads the config's. It accepts `-c` and `-l`.
