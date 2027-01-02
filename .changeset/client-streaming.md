---
"specmint": patch
---

`client: { streaming: true }` makes operations that answer with server-sent events (`text/event-stream`) or JSON Lines (`application/x-ndjson`, `application/jsonl`) return an async generator of typed items, with fetch or axios. It is off by default and then the generated files are unchanged, but the run now warns that such an operation is read whole.
