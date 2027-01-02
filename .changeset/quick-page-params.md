---
"specmint": patch
---

Checking the page param of an infinite query is fast when it is built from deeply nested `allOf`, where it could take seconds. Page params that mix maps with other types, or that can only be `null`, are now written or skipped as TypeScript would accept them.
