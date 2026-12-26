---
"specmint": patch
---

Factories and handlers write a helper or an import only when the file uses it, so generated files pass `tsc --noUnusedLocals --noUnusedParameters` without the default banner. A handler for an operation with no response body now types its status option, a spec with no operations writes an empty handlers file, and a spec with no component schemas writes an empty Zod file.
