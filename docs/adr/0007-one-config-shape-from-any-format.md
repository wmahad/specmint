---
status: superseded by ADR-0011
---

# One config shape, whatever format it comes from

Core's `Config` is format-agnostic: the Rust CLI reads it from TOML, and the npm package evaluates `specmint.config.ts` itself and hands core its default export as JSON. The npm CLI looks for a config in the order other JS tools use (TypeScript first, `.mts` before `.ts` because Node never has to guess its module type, then plain JS, then TOML).

The legacy source keys `path` and `url` and the flat naming aliases are still accepted next to `input` and the nested naming rules, so older configs keep working until #17 replaces the config shape.

A plugin's `output.path` names one file for `ts`, `zod`, `faker` and `msw`, so anything that does not end in `.ts` is a config error, and a folder for `client` and `reactQuery`, where `.ts` is one. In kubb v5 a path without an extension is a folder with one file per schema, which specmint does not write, and `mode: "file"` without an extension fails there too; kubb takes `.mts`, but `output.extension` only maps `.ts` imports. An absolute path writes what the equivalent relative path writes, inside or outside the output folder; a file on another Windows drive has no relative path, so it is imported by its absolute one.
