---
"specmint": patch
---

Files that plugins write to different folders import each other by the right relative path. Before, `faker`, `msw` and `zod` files in a subfolder imported the types and factories as if they sat in the output folder itself, so the imports did not resolve.
