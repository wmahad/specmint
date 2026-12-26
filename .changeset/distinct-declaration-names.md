---
"specmint": minor
---

No two declarations share a name in an output file. A collision gets a `_2` suffix in every plugin, and both `generate` and `validate` report it as a spec problem. Factory names now take the faker naming case. Breaking: factory names that differed only by case now follow the faker naming case (for example `create_Date` becomes `createDate`), and names that collide get a `_2` suffix, so imports of those names change.
