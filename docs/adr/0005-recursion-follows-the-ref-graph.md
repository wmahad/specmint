# Recursion follows the spec's ref graph

Recursive schemas are found from the `$ref` graph (strongly connected components, as kubb's `circularNames`), not cut off at a numeric depth. Acyclic trees are generated in full; only real cycles are broken.

## Consequences

- Factories break a self-reference with `undefined` and a mutual cycle with a lazy getter.
- The zod plugin writes a property that closes a cycle as a getter, Zod 4's typed way to recurse: a `z.lazy` that closes a cycle leaves TypeScript inferring `any` (TS7022). Inside a getter, refs need no `z.lazy`. An array or union component on a cycle has no property to turn into a getter, so the getter writes it out in place and recurses through an object schema. A cycle with no object on it has no getter to write, so each component on it is annotated with its type, `z.ZodType<Forest>` (`z.ZodMiniType<Forest>` for `zod/mini`). kubb writes a bare `z.ZodType`, which leaves the type `unknown`; we name the real one. Each name has one type: when the ts plugin is on, zod.ts imports those types from its file, and when it is off, zod.ts writes them itself, unexported, with any other component they reference written as `z.infer<typeof xSchema>`. The ts plugin is not a plugin dependency of zod. The zod plugin checks whether it is on with `plugins.is_on`, the same rule core uses (ADR 0002), and reads the ts plugin's import path and type names from that crate, as the msw plugin does.
- The ref graph keeps an `IndexMap` adjacency list so output order is stable.
