---
"specmint": patch
---

No two declarations share a name in an output file. A collision gets a `_2` suffix in every plugin, and both `generate` and `validate` report it as a spec problem. Factory names now take the faker naming case.
