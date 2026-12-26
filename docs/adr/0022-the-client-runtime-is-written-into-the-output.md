# The client runtime is written into the output

The client plugin writes a small fetch runtime into `.specmint/` at the root of the output: `types.ts`, `serializers.ts`, `mediaTypes.ts`, `transport.ts`, `client.ts`, and a `config.ts` written for each spec. Each operation's function imports from it, so generated code never imports `specmint` and apps need no runtime dependency, as kubb v5's `plugin-fetch` does with its bundled `.kubb/` folder. We chose this over a runtime package because specmint is a dev dependency and a published runtime would need its own versioning against the generated code.

## Consequences

- The client follows kubb v5's `plugin-fetch` for GET operations: one function per operation in its own file under `output.path` (default `clients`) with a barrel, taking `<Op>Options` and returning `RequestResult<<Op>Responses>` with `status`, `data`, `error`, `contentType`, `headers`, `request` and `response`, plus `.unwrap()`. A call throws `ResponseError` on a non-2xx status unless it passes `throwOnError: false`, kubb's default.
- The runtime is trimmed to what generated code uses. A transport is a function from a resolved request to a `Request` and `Response`, and the default one is alone in `transport.ts`, so another transport replaces that file.
- The parsed spec keeps a parameter's `style` wherever it differs from OpenAPI's default, `explode` wherever the spec sets it, and the media type of a parameter described with `content`. A function passes these to the runtime as `styles`, which a call can override per parameter. A JSON media type sends the value JSON-encoded in place of `style` and `explode`; a run warns about another media type it cannot encode.
- A path parameter that is missing, empty or serializes to a `.` or `..` segment throws before anything is sent, so a call never reaches another endpoint.
- Cookie parameters are sent in a `Cookie` header with the `form` style, which OpenAPI explodes by default; kubb does not. A browser forbids setting that header and drops it, so there only the browser's own cookies are sent, controlled by `options.credentials`.
- A success is any `2xx` response. When the spec declares none, `default` types `data`, and without a `default` it is `unknown`.
- A `baseURL` containing `${…}` is written as a template literal, as kubb does.
- A GET request has no body with `fetch`, so a run warns about a GET operation that declares one.
- The barrel re-exports the runtime, so `client`, `createClient` and `isResponseError` import from the same place as the functions. A function whose name equals a runtime import imports that runtime value under a `specmint` prefix. A function name that is `index`, which the barrel file takes, or already used gets a number and a warning.
- Runtime files carry the import extension like every other generated file, so the output runs in Node with type stripping when `output.extension` is `.ts`.
- A run reports each operation the client skips as its own warning.
