---
"specmint": patch
---

zod: `importPath: "zod/mini"` output uses zod/mini's functional forms (`z.optional`, `z.nullable`, `z.catchall`, `.check(...)`), so it loads and type-checks. Cycle types that reach a TypeScript `enum` match their zod schema, and a nullable `asConst` enum keeps `| null` in array items and unions. A `oneOf` member that is nullable or an `allOf` of objects is now strict, a nullable `allOf` part is merged, and a member left open because it is recursive is reported.
