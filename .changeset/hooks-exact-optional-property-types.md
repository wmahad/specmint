---
"specmint": patch
---

reactQuery hooks compile with `exactOptionalPropertyTypes`: `useX` failed with TS2352 where the generated file is type-checked, which is with `output.defaultBanner: false` or a custom banner, since the default banner starts with `// @ts-nocheck`. With `hooks`, each query factory now takes the query key type as a second type parameter.
