---
"specmint": patch
---

New `swr` plugin: a `useSWR` hook for each query and a `useSWRMutation` hook for each mutation, with key helpers. Hooks take `shouldFetch` to hold a request back, and query hooks take `immutable` to keep cached data as it is.
