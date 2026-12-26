---
"specmint": minor
---

The client plugin's `transport: "axios"` sends requests with axios instead of fetch, as kubb v5's `plugin-axios` does. Only `.specmint/transport.ts` and what the barrel exports from it change: the functions, results, validation and React Query hooks stay the same, a call's `options` are axios request config such as `{ timeout }`, and `getAxiosInstance()` and `createAxiosTransport(instance)` reach the axios instance. Install `axios` 1.7 or later in your app to use it.

`importPath` points the generated functions at a client module you write, as kubb v5's `plugin-client` does, and writes no runtime; the client's barrel then lists only the functions. The README holds a complete module to start from, with what each call passes it, including `revive` when `adapter.dateType` or `adapter.integerType` maps types, and `parseJson` for responses that hold a `bigint`. `transport` or `baseURL` beside `importPath` is a config error.

Files a plugin writes outside the output folder, such as reactQuery's hooks with `output.path: "../shared/hooks"`, now import back into it by the right path.
