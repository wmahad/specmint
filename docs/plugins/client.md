# client

Writes one typed function per operation into `clients/`, and a small runtime into `.specmint/`, so fetch needs no dependency. Needs `ts`.

```ts
const { data } = await getPetById({ path: { petId: 1 } });
```

| Option | Default | |
| --- | --- | --- |
| `output` | `{ path: "clients" }` | |
| `baseURL` | | Default base URL, `${…}` allowed. Without it, the one [`adapter.server`](../config.md#type-mapping) picks |
| `transport` | `"fetch"` | `"axios"` |
| `returnType` | `"full"` | `"data"` resolves to the body, `"plain"` to the result without `.unwrap()` |
| `throwOnErrorDefault` | `true` | `false` returns errors instead of throwing |
| `validator` | `false` | `"zod"`, or `{ request, params, response }` with `"zod"` each. Needs the zod plugin |
| `importPath` | | Call [your own client](../custom-client.md) |
| `naming`, `overrides` | | `case`, `prefix` and `suffix` of function names |

## Results and errors

By default a call resolves to `{ status, data, error, contentType, headers, request, response }`, narrowed by `status`. An error status throws a `ResponseError`, and a failed validation a `ValidationError`. With `throwOnError: false`, on the call or by default, an error status and a response that fails validation are returned as `error`. A request that fails validation always throws.

## Base URL and auth

```ts
client.setConfig({ baseURL: "https://staging.example.com", auth: () => getToken() });
```

`auth` is a token, or a callback that gets the security scheme, and is sent where an operation's `security` asks for it. An operation's or path's own `servers` win over `baseURL`.

## Request bodies

JSON, URL-encoded forms, `multipart/form-data`, binary and text bodies are encoded by their media type. When an operation takes several, pick one with `contentType`. The run warns about a media type it cannot encode.

## Axios

`transport: "axios"` needs axios 1.7 or later: `pnpm add axios`. A call's `options` are then axios request config, such as `{ timeout: 1000 }`.

- `getAxiosInstance()` returns the instance, for interceptors and defaults. To use your own, pass `transport: createAxiosTransport(instance)` to `client.setConfig` or to one call.
- Response interceptors must return the whole response, not `response.data`.
- Use the call's own `headers` and `body`: the transport sets those, `url`, `method` and response parsing itself.
