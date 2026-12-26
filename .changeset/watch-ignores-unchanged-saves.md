---
"specmint": patch
---

`--watch` no longer reports a file as changed when its bytes are the same as last time, so after a successful run a save with no edits stays silent (after a failed run any save retries), an edit made while the config is loading is no longer missed, and macOS no longer shows a spurious "changed" line and rebuild right after watch mode starts.
