---
"specmint": patch
---

The React Query plugin no longer writes infinite queries with an object page param, or with `optionalType: "undefined"` an object `initialPageParam`, that do not type-check. It now writes the ones it skipped although both types are the same.
