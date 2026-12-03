# One config shape, whatever format it comes from

Core's `Config` is format-agnostic: the Rust CLI reads it from TOML, and the npm package evaluates `specmint.config.ts` itself and hands core its default export as JSON. The npm CLI looks for a config in the order other JS tools use (TypeScript first, `.mts` before `.ts` because Node never has to guess its module type, then plain JS, then TOML).

## Consequences

- The legacy source keys `path` and `url` and the flat naming aliases are still accepted next to `input` and the nested naming rules, so older configs keep working until #17 replaces the config shape.
- `--mode types` never cleans the output folder, so it doesn't wipe the factories and handlers that a full run wrote.
