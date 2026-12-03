# Recursion follows the spec's ref graph

Recursive schemas are found from the `$ref` graph (strongly connected components, as kubb's `circularNames`), not cut off at a numeric depth. Acyclic trees are generated in full; only real cycles are broken.

## Consequences

- Factories break a self-reference with `undefined` and a mutual cycle with a lazy getter.
- The zod plugin writes a property that closes a cycle as a getter, Zod 4's typed way to recurse: a `z.lazy` that closes a cycle leaves TypeScript inferring `any` (TS7022). Inside a getter, refs need no `z.lazy`. An array or union component on a cycle has no property to turn into a getter, so the getter writes it out in place and recurses through an object schema. A cycle with no object on it is still untyped (#125).
- The ref graph keeps an `IndexMap` adjacency list so output order is stable.
