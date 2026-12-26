---
"specmint": minor
---

The client writes a function for every HTTP method except TRACE and sends request bodies by media type. Binary bodies and files are typed `Blob`, and recursive request types no longer crash the run with `stripReadonly`.
