---
"specmint": patch
---

`--watch` no longer reports a file as changed when its bytes are the same as last time, so a save with no edits stays silent and macOS no longer shows a spurious "changed" line and rebuild right after watch mode starts.
