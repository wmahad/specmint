---
"specmint": minor
---

The reactQuery plugin writes suspense, infinite and full-result hooks, following kubb v5. With `hooks`, `suspense: true` adds `useXSuspense` on `useSuspenseQuery`. `infinite` adds an infinite key helper and `infiniteQueryOptions` factory for each query that takes its `queryParam`, and with `hooks` `useXInfinite` and `useXSuspenseInfinite`; `nextParam` and `previousParam` read the next and previous page params from paths in the response, `getNextPageParam` and `getPreviousPageParam` take TypeScript function expressions, and by default pages are counted until an empty one. The run warns when counting pages of a response that isn't an array, and skips, with a warning, an infinite query that would not type-check. `returnType: "full"` resolves queries and mutations to the client's whole result with its status and typed headers; with a client whose `returnType` is `data` it is a config error. Query keys now keep a falsy request body such as `false` or `0`.
