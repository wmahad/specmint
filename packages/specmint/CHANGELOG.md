# specmint

## 0.2.0

### Minor Changes

- c0afac2: The client writes a function for every HTTP method except TRACE and sends request bodies by media type. Binary bodies and files are typed `Blob`, and recursive request types no longer crash the run with `stripReadonly`.
- 98c78f4: The client sends each operation's `security`: `client.setConfig({ auth })` or a call's `auth` takes a token or a callback per scheme, placed as an API key in a header, query or cookie, or as a basic, bearer or other `Authorization` credential, and `security: []` sends none. An operation's or path's `servers` win over the configured base URL, and a call's `baseURL`, sent as given, wins over both. Result `headers` suggest the header names the status declares. A security requirement naming an undeclared scheme is now a spec problem, extra `servers` entries are a note, and a run warns when two schemes of one requirement share a header, query parameter or cookie. `throwOnErrorDefault` sets whether calls throw by default, with types following, and `returnType` picks `full`, `data` (the body) or `plain` (the result without `.unwrap()`). A `mutualTLS` security scheme no longer fails the run.
- c0afac2: No two declarations share a name in an output file. A collision gets a `_2` suffix in every plugin, and both `generate` and `validate` report it as a spec problem. Factory names now take the faker naming case. Breaking: factory names that differed only by case now follow the faker naming case (for example `create_Date` becomes `createDate`), and names that collide get a `_2` suffix, so imports of those names change.
- e0bc304: Swagger 2.0 specs are accepted as `input`. They are converted to OpenAPI 3.0 before parsing, as kubb does with swagger2openapi, so every plugin generates the same output as for the converted spec. Anything with no OpenAPI 3.0 form, and any field Swagger 2.0 doesn't define, is reported as a spec problem or note at its Swagger location, as is every other finding about the spec.
- cb0b18d: ts: the `enum` option takes kubb v5's `type` values `constEnum` and `inlineLiteral` beside `asConst`, `enum` and `literal`, plus `constCasing`, `typeSuffix` and `keyCasing`. New `optionalType` (`questionToken`, `undefined`, `questionTokenAndUndefined`), `arrayType` (`array`, `generic`) and `operations` (`export`, `inline`) options. With `operations: "inline"`, factories, handlers and client functions declare the operation types they use locally instead of importing them. Under `enum.type: "literal"` inline parameter and error-code enums are now literal types, as in kubb, instead of TypeScript enums. Factories cast enum picks with `Extract<…>`, so they type-check with `exactOptionalPropertyTypes`.
  
  **Breaking:** with `enum.type` `enum` or `constEnum`, an unset `keyCasing` is now `none`, as in kubb, so members are named by their raw values (`'in-progress' = 'in-progress'`, not `InProgress`). Set `enum.keyCasing: "pascalCase"` or `naming.enumMember` to keep cased names. Negative numbers keep their sign when keys are cased (`Minus1`), and a `__proto__` value or property is written as a computed key.

### Patch Changes

- e97bbc7: Factories and handlers write a helper or an import only when the file uses it, so generated files pass `tsc --noUnusedLocals --noUnusedParameters` without the default banner. A handler for an operation with no response body now types its status option, a spec with no operations writes an empty handlers file, and a spec with no component schemas writes an empty Zod file.
- 950c3cc: `--watch` no longer reports a file as changed when its bytes are the same as last time, so after a successful run a save with no edits stays silent (after a failed run any save retries), an edit made while the config is loading is no longer missed, and macOS no longer shows a spurious "changed" line and rebuild right after watch mode starts.
- c0afac2: zod: `importPath: "zod/mini"` output uses zod/mini's functional forms (`z.optional`, `z.nullable`, `z.catchall`, `.check(...)`), so it loads and type-checks. Cycle types that reach a TypeScript `enum` match their zod schema, and a reference to a nullable `asConst` or `enum` enum keeps `| null` in types.ts wherever it is written. A `oneOf` member that is nullable or an `allOf` of objects is now strict, a nullable `allOf` part is merged, and a member left open because it is recursive or cannot be merged is reported once. An `allOf` member whose parts are all nullable keeps `null`. An object with `additionalProperties` beside `properties` gets an index signature that TypeScript accepts, with a warning when a property type widens it.

## 0.1.0

### Minor Changes

- aca85c8: First public version. The native binary installs from one npm package per platform, listed as optional dependencies, with a musl binary for Alpine and other musl Linux.
