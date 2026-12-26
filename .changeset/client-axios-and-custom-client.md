---
"specmint": minor
---

The client plugin's `transport: "axios"` sends requests with axios instead of fetch, as kubb v5's `plugin-axios` does. Only `.specmint/transport.ts` and what the barrel exports from it change: the functions, results, validation and React Query hooks stay the same, a call's `options` are axios request config such as `{ timeout }`, and `getAxiosInstance()` and `createAxiosTransport(instance)` reach the axios instance. Install `axios` 1.7 or later in your app to use it.

`importPath` points the generated functions at a client module you write, as kubb v5's `plugin-client` does, and writes nothing into `.specmint/`; the client's barrel then lists only the functions. The README lists what the module must export and what each call passes it. `transport` or `baseURL` beside `importPath` is a config error.
