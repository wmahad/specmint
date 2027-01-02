# Your own client

`plugins.client.importPath` makes the generated functions call a module you write, and no runtime is written:

```ts
client: { importPath: "../../client" }
```

A relative path is read from the client's folder and written as given, so add an extension if your imports need one. `transport` and `baseURL` cannot be set beside it, and barrels do not re-export your module.

To start from a full client, generate once without `importPath` and copy `.specmint/`. This smaller one works with every `returnType` and with the React Query and Vue Query hooks:

```ts
type Body<T> = T extends { contentType: string; data: infer TData } ? TData : T;
type Success<T> = Body<T[Extract<keyof T, `2${string}`>]>;
type Failure<T> = Body<T[Exclude<keyof T, `2${string}`>]>;

export type Options<TData, ThrowOnError extends boolean = true> = TData & {
  client?: typeof client;
  throwOnError?: ThrowOnError;
  signal?: AbortSignal;
  security?: unknown;
  contentType?: string | { request?: string };
  styles?: { path?: object; query?: object; header?: object; cookie?: object; encodings?: object };
  validators?: object;
};

type Parts = { path?: unknown; query?: unknown; headers?: unknown; cookies?: unknown; body?: unknown };
type Config = Options<Parts, boolean> & {
  method: string;
  url: string;
  serverURL?: string;
  parseJson?: (text: string) => unknown;
  revive?: (status: number, data: unknown) => unknown;
};

export type RequestResult<TResponses, ThrowOnError extends boolean = true, _THeaders = unknown, TInvalid = never> =
  | { status: number; data: Success<TResponses>; error: undefined }
  | (ThrowOnError extends true ? never : { status: number; data: undefined; error: Failure<TResponses> | TInvalid });

type Unwrapped<T, ThrowOnError extends boolean> = ThrowOnError extends true ? (T extends { data: infer TData } ? TData : never) : T;
export type UnwrappedResult<TResponses, ThrowOnError extends boolean = true, THeaders = unknown, TInvalid = never> = Unwrapped<
  RequestResult<TResponses, ThrowOnError, THeaders, TInvalid>,
  ThrowOnError
>;
export type Unwrappable<T> = Promise<T> & { unwrap: () => Promise<Unwrapped<Extract<T, { error: undefined }>, true>> };
export type ResponseErrorOf<TResponses> = Error & { status: number; data: Failure<TResponses> };
export class ValidationError extends Error {}

export const settings = { baseURL: "" };

const asText = (value: unknown) => (value instanceof Date ? value.toISOString() : String(value));
const entries = (values: unknown) =>
  Object.entries(values ?? {}).flatMap(([name, value]) => (value === undefined ? [] : [[name, asText(value)] as [string, string]]));

export async function client<TResponses, ThrowOnError extends boolean = true, THeaders = unknown, TInvalid = never>(
  config: Config,
): Promise<RequestResult<TResponses, ThrowOnError, THeaders, TInvalid>> {
  let url = (config.serverURL ?? settings.baseURL) + config.url;
  for (const [name, value] of entries(config.path)) url = url.replace(`{${name}}`, () => encodeURIComponent(value));
  const query = new URLSearchParams(entries(config.query)).toString();
  const headers = new Headers(entries(config.headers));
  if (config.body !== undefined) headers.set("content-type", "application/json");
  const response = await fetch(query ? `${url}?${query}` : url, {
    method: config.method,
    headers,
    body: config.body === undefined ? null : JSON.stringify(config.body),
    signal: config.signal ?? null,
  });
  const { status } = response;
  const text = await response.text();
  const parsed = text ? (config.parseJson ?? JSON.parse)(text) : undefined;
  const body = parsed !== undefined && config.revive ? config.revive(status, parsed) : parsed;
  if (!response.ok && config.throwOnError) {
    throw Object.assign(new Error(`${config.method} ${url} failed with status ${status}`), { status, data: body });
  }
  const result = response.ok ? { data: body, error: undefined } : { data: undefined, error: body ?? { status, statusText: response.statusText } };
  return { status, ...result } as RequestResult<TResponses, ThrowOnError, THeaders, TInvalid>;
}

export function resolveThrowOnError<ThrowOnError extends boolean>(value: ThrowOnError | undefined, fallback: boolean): ThrowOnError {
  return (value ?? fallback) as ThrowOnError;
}

export function withUnwrap<T extends { data: unknown; error: unknown }>(promise: Promise<T>): Unwrappable<T> {
  const unwrap = async () => {
    const { data, error } = await promise;
    if (error !== undefined) throw error;
    return data;
  };
  return Object.assign(promise, { unwrap }) as Unwrappable<T>;
}

export function unwrapResult<T extends { data: unknown }, ThrowOnError extends boolean>(
  promise: Promise<T>,
  throwOnError: ThrowOnError,
): Promise<Unwrapped<T, ThrowOnError>> {
  return promise.then((result) => (throwOnError ? result.data : result) as Unwrapped<T, ThrowOnError>);
}
```

Leave out the exports your config doesn't use:

| Export | Needed for |
| --- | --- |
| `client`, `Options`, `resolveThrowOnError` | always |
| `RequestResult`, `Unwrappable`, `withUnwrap` | `returnType: "full"` (default) |
| `UnwrappedResult`, `unwrapResult` | `returnType: "data"` |
| `RequestResult` | `returnType: "plain"` |
| `ValidationError` | `validator` checking responses |
| `ResponseErrorOf`, `UnwrappedResult` | reactQuery, vueQuery |

`client` receives everything in `Options`, plus `method`, `url` with its `{param}` placeholders and `serverURL`. Applying them is up to you: the example ignores `security`, `styles`, `validators`, cookies, and anything that isn't JSON.

- **Dates and bigints:** with `dateType: "date"` or `integerType: "bigint"`, parse the response text with `parseJson` when it is given, then pass the result through `revive(status, data)`, for errors too and before validating. `JSON.stringify` throws on a `bigint`, so send one with a replacer that uses `JSON.rawJSON`.
- **Base URL:** `adapter.server` does not reach your client. Set the URL in your module.

The full interface is in [ADR 0022](adr/0022-the-client-runtime-is-written-into-the-output.md).
