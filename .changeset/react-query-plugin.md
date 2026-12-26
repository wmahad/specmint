---
"specmint": minor
---

New `reactQuery` plugin, following kubb v5's `plugin-react-query`: for each GET operation it writes a query key helper, its type and a TanStack Query v5 `queryOptions` factory, and for each POST, PUT, PATCH and DELETE a mutation key helper and a `mutationOptions` factory, all calling the generated client with typed variables, data and errors. `hooks: true` adds `useX` hooks taking TanStack options, including your own `queryKey` or `mutationKey`, and client options. `query` and `mutation` pick the methods and import path, or `false` turns one off. Operations it writes nothing for, such as streaming `text/event-stream` responses, are reported as warnings, and so are operations whose keys look the same, since keys carry no method. It needs the `ts` and `client` plugins.
