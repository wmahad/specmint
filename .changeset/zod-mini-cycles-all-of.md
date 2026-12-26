---
"specmint": patch
---

zod: `importPath: "zod/mini"` output uses zod/mini's functional forms (`z.optional`, `z.nullable`, `z.catchall`, `.check(...)`), so it loads and type-checks. Cycle types that reach a TypeScript `enum` match their zod schema, and a reference to a nullable `asConst` or `enum` enum keeps `| null` in types.ts wherever it is written. A `oneOf` member that is nullable or an `allOf` of objects is now strict, a nullable `allOf` part is merged, and a member left open because it is recursive or cannot be merged is reported once. An `allOf` member whose parts are all nullable keeps `null`. An object with `additionalProperties` beside `properties` gets an index signature that TypeScript accepts, with a warning when a property type widens it.
