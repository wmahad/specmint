# One config shape, from TypeScript or JSON

Users write `specmint.config.ts` (or `.mts`, `.js`, `.mjs`); the npm package evaluates it and hands core its default export as JSON. The Rust CLI, kept for development and benchmarks, cannot evaluate TypeScript, so it reads the same shape from `specmint.config.json`. This supersedes ADR 0007, where the Rust CLI read TOML: TOML configs are gone (#17), because a second format meant a second shape to keep in step with the first.

## Consequences

- `specmint.config.json` is the contract between the npm package and core, and the shape #18 generates TypeScript types from.
- A JSON config can't hold comments or functions, so function and promise configs (#38) only work through the npm package. An array of named configs is plain data, so both CLIs read it: core splits the array and checks the names and output folders, and each CLI generates the configs one by one.
- The npm CLI looks for a config in the order other JS tools use: `.mts` before `.ts` because Node never has to guess its module type, then plain JS, then `specmint.config.json`.
- Option names follow kubb v5 in camelCase where kubb has the same option, so a kubb config ports by renaming plugins, not options.
