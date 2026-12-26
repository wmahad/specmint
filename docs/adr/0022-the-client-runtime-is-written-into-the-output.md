# The client runtime is written into the output

The client plugin writes a small fetch runtime into `.specmint/` at the root of the output: `types.ts`, `serializers.ts`, `mediaTypes.ts`, `client.ts`, and a `config.ts` written for each spec. Each operation's function imports from it, so generated code never imports `specmint` and apps need no runtime dependency, as kubb v5's `plugin-fetch` does with its bundled `.kubb/` folder. We chose this over a runtime package because specmint is a dev dependency and a published runtime would need its own versioning against the generated code.

## Consequences

- The client follows kubb v5's `plugin-fetch` for GET operations: one function per operation in its own file under `output.path` (default `clients`) with a barrel, taking `<Op>Options` and returning `RequestResult<<Op>Responses>` with `status`, `data`, `error`, `contentType`, `headers`, `request` and `response`, plus `.unwrap()`. A call throws `ResponseError` on a non-2xx status unless it passes `throwOnError: false`, kubb's default.
- The runtime is trimmed to what generated code uses. Request bodies, security, servers, retries, validation, streaming and other transports arrive with their own issues and extend these files; a transport is a function from a resolved request to a `Request` and `Response`, so another transport only swaps `defaultTransport`.
- The parsed spec keeps a parameter's `style` and `explode` only where the spec sets them away from OpenAPI's defaults, and a function passes them to the runtime as `styles`, which a call can override per parameter. The runtime's defaults are OpenAPI's, so a parameter without an entry is serialized as the spec means.
- The barrel re-exports the runtime, so `client`, `createClient` and `isResponseError` import from the same place as the functions. A function whose name equals a runtime import imports that runtime value under a `specmint` prefix.
- Runtime files carry the import extension like every other generated file, so the output runs in Node with type stripping when `output.extension` is `.ts`.
- Until the client writes every method, a run reports the operations it skipped as a warning.
