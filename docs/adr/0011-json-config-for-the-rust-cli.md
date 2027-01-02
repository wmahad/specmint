# One config shape, from TypeScript or JSON

Users write `specmint.config.ts` (or `.mts`, `.js`, `.mjs`); the npm package evaluates it and hands core its default export as JSON. The Rust CLI, kept for development and benchmarks, cannot evaluate TypeScript, so it reads the same shape from `specmint.config.json`. This supersedes ADR 0007, where the Rust CLI read TOML: TOML configs are gone (#17), because a second format meant a second shape to keep in step with the first.

## Consequences

- `specmint.config.json` is the contract between the npm package and core, and the shape #18 generates TypeScript types from.
- A JSON config can't hold comments or functions, so function and promise configs (#38) only work through the npm package. An array of named configs is plain data, so both CLIs read it: core splits the array and checks the names and output folders, and each CLI generates the configs one by one.
- The npm CLI looks for a config in the order other JS tools use: `.mts` before `.ts` because Node never has to guess its module type, then plain JS, then `specmint.config.json`.
- Option names follow kubb v5 in camelCase where kubb has the same option, so a kubb config ports by renaming plugins, not options.
- A plugin's `output.path` names one file for `ts`, `zod`, `faker` and `msw`, so anything that does not end in `.ts` or `.mts` is a config error, and a folder for `client` and `reactQuery`, where `.ts` is one, except that a flat `sdk` may be one file (ADR 0027). In kubb v5 a path without an extension is a folder with one file per schema, which specmint does not write, and `mode: "file"` without an extension fails there too; kubb takes `.mts` as well.
- An import of an `.mts` file always names its ending, because no resolver finds it without one: `.mts` under the default `output.extension` and under `.ts`, and `.mjs` under `.js`.
- An absolute `output.path` writes what the equivalent relative path writes, inside or outside the output folder; a file on another Windows drive has no relative path, so it is imported by its absolute one. Two plugins that write one file are a config error, whichever way each path is written. Case is ignored on every system, so a config that works on Linux also works on macOS and Windows, and plugins that are on but left out of the run count too. Two symlinked paths to one file, and two Unicode forms of one name, are not detected.
