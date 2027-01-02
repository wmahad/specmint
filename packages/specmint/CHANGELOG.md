# specmint

## 0.5.2

### Patch Changes

- 0254ce8: New `swr` plugin: a `useSWR` hook for each query and a `useSWRMutation` hook for each mutation, with key helpers. Hooks take `shouldFetch` to hold a request back, and query hooks take `immutable` to keep cached data as it is.

## 0.5.1

### Patch Changes

- ff4a3cf: The reactQuery plugin takes kubb v5's `customOptions: { importPath, name }`: every generated hook passes its options through your own hook, typed by a generated `HookOptions` map. The first run writes a starter file, which later runs never overwrite; when the config no longer names it, `output.clean` keeps an edited one with a warning, unless the cache of earlier runs is gone. Existing output is unchanged.
- 0058dde: The reactQuery plugin takes `queryKey` and `mutationKey`, each `{ preset, prefix, template }`, to change the keys it writes: `preset: "operationId"` keys by operation id instead of by url, `prefix` adds entries in front, and `template` places the default entries with `"{default}"`. The default keys are unchanged.
- 85310ee: The React Query plugin no longer writes infinite queries with an object page param, or with `optionalType: "undefined"` an object `initialPageParam`, that do not type-check. It now writes the ones it skipped although both types are the same.
- 6b8aa1b: Properties become required in types, zod schemas and factories when `required` names them from another part of an `allOf`: `{ allOf: [Pet], required: [name] }` and `{ allOf: [Pet, { type: object, required: [name] }] }` are now `Pet & { name: string }`.
  
  In a `oneOf`, zod now rejects unknown keys in such a member, as it does for the other members.
  
  Schemas, parameters and other components that are only `$ref`s to each other are a spec problem instead of a crash.

## 0.5.0

### Minor Changes

- 00f2392: The factory of an `allOf` of numbers, strings, booleans, enums or arrays returns one value that fits every member, instead of an object. When the members exclude each other, such as a `uuid` with an `email`, the value fits the first member and the run prints a warning.
  
  Also fixed:
  
  - The factory of an array that contains itself, such as `Tree: Tree[]`, returns `[]` instead of overflowing the stack.
  - Two `multipleOf` steps with decimals are merged: 0.2 beside 0.3 is `multipleOf: 0.6`.
- 0e23edd: With `plugins.ts.operations: "inline"`, generated files import schema types through a namespace, `import type * as types from '../types'`, and write `types.Pet`. Schemas named like something those files use, such as `Options`, `Error` or `HttpResponse`, no longer break them.
  
  **Update your imports:** schemas that got a `_2` suffix only because of such a name go back to the spec's name. `Blob` and `Record` keep the suffix. Output with the default `operations` is unchanged.
- 7a71d26: Output paths:
  
  - A plugin's `output.path` can be absolute. Imports and barrels are the ones the same relative path gives.
  - Two plugins that write the same file are now a config error, also when the paths differ only in upper and lower case, and also when `--plugins` or `--mode` leaves one of them out. Before, the later file could replace the other.
  - A `ts`, `zod`, `faker` or `msw` path that does not end in `.ts` or `.mts` is now a config error.
  - Imports of `.mts` files resolve with every `output.extension`, and a root barrel re-exports them.
  - Paths that leave the output folder are written in their shortest form, `'../shared/types'` instead of `'./../shared/types'`.
- 9f1e76f: The zod plugin takes three of kubb v5's options:
  
  - `mini: true` writes Zod Mini schemas and imports `zod/mini`.
  - `compile: true`, or `{ strict: true }`, wraps schemas in `z.compile(...)` (Zod 4.5). Schemas Zod cannot compile are left as they are and named in a warning.
  - `typeGuards: true`, or `{ is, assert }`, writes `isPet` and `assertPet` beside each schema (Zod 4.6).
  
  Fixes, with or without these options:
  
  - An `allOf` member without a type, such as `{ minimum: 1 }` or `{ description }`, no longer makes zod reject every value: its limits are written into the type beside it. A limit that cannot be written there is a note.
  - `null` is allowed in an `allOf` only when every typed member allows it, or with `nullable: true` beside it.
  - A schema with no type or properties, typed `unknown`, is `z.unknown()` instead of an object.
  - A discriminated union whose members share a tag is a plain union with a warning. It threw on every parse.
  - Deeply nested inline schemas no longer take exponentially long to generate.
  - In a root barrel, the client runtime's functions win over a type guard or factory of the same name, with a warning.

### Patch Changes

- 8bc6a66: Limits written on a schema are kept or reported:
  
  - zod schemas check `multipleOf`, as in `z.int().multipleOf(3)`. They ignored it before, so values that break it are now rejected. Factories keep to it for integers mapped to `bigint` too.
  - An integer with a fractional limit (`minimum: 2.5`) or one beyond 64 bits (`maximum: 18446744073709551615`, common on `uint64`) is typed `number` instead of `unknown`, and its zod schema accepts integers again.
  - In a spec that uses 3.1 type lists, `type: [string, integer]` beside an `allOf` that only describes or limits is `string | number` instead of `unknown`.
  - New notes for limits no value satisfies together (`minLength: 5` with `maxLength: 2`), for a limit beside `oneOf` or `anyOf`, which generated code does not check, and for array items that are nullable through an `allOf` with a member that has no type.
- 50925ed: A union keeps the `null` its schema allows:
  
  - `properties` beside a `oneOf` or `anyOf`, with no `type`, no longer drop the `null` of a nullable member from types and zod schemas.
  - A union with a `discriminator` and a nullable member has `| null` in its type, as its zod schema already did. That zod schema now checks the member's tag too, where it accepted any value, unless the member is recursive, and its factory type-checks.
  - `properties` beside a `oneOf` or `anyOf` no longer apply to members that are not objects: `oneOf: [integer, Pet]` is `number | (Pet & { ... })`, also when the members are unions themselves, and its factory returns values its zod schema accepts. As in any other `oneOf`, the object members are strict in zod, so they now reject keys they do not declare.
  - A new note when a `type` beside a union rules out the `null` a member allows, which the generated code accepts.
- 72033d4: Types, zod schemas and factories agree on schemas that mix types with keywords for objects:
  
  - `allOf: [Pet, { required: [name] }]` makes `name` required, where zod accepted a missing one.
  - A string, number, enum or array beside `{ required }` or `{ additionalProperties }` in an `allOf` keeps its own type and schema, where zod rejected every value.
  - A written `type` wins over keywords for another type: `{ type: string, required: [a] }` and `{ type: integer, minLength: 2 }` are `string` and `number` instead of `unknown`.
  - When a required property leads back to its own `allOf`, `required` is checked only some levels deep, and a note says so.
  
  Generating no longer takes exponentially long when an `allOf` or `oneOf` reaches the same schema by more than one path, and a recursive union that refers to itself through an alias no longer crashes the zod plugin.

## 0.4.1

### Patch Changes

- 1f0f86e: reactQuery writes the infinite query when `nextParam` or `previousParam` reads a value of the page query parameter's own type and that type is an `allOf` around a nullable enum or union, or a list, map or object holding an `allOf` around a nullable schema. Before, it skipped the query and warned that the parameter does not accept the value.
- 1b908fc: A `oneOf` or `anyOf` with another keyword beside it, such as `type: object`, is no longer nullable unless the spec says so. `{ type: object, oneOf: [Cat, Dog] }` was typed `Cat | Dog | null`, its zod schema accepted `null`, and it is now `Cat | Dog`, as without the `type`.

## 0.4.0

### Minor Changes

- b28ac8d: The client plugin's `transport: "axios"` sends requests with axios instead of fetch, as kubb v5's `plugin-axios` does. Only `.specmint/transport.ts` and what the barrel exports from it change: the functions, results, validation and React Query hooks stay the same, a call's `options` are axios request config such as `{ timeout }`, and `getAxiosInstance()` and `createAxiosTransport(instance)` reach the axios instance. Install `axios` 1.7 or later in your app to use it.
  
  `importPath` points the generated functions at a client module you write, as kubb v5's `plugin-client` does, and writes no runtime; the client's barrel then lists only the functions. The README holds a complete module to start from, with what each call passes it, including `revive` when `adapter.dateType` or `adapter.integerType` maps types, and `parseJson` for responses that hold a `bigint`. `transport` or `baseURL` beside `importPath` is a config error.
  
  Files a plugin writes outside the output folder, such as reactQuery's hooks with `output.path: "../shared/hooks"`, now import back into it by the right path.
- b22bcb4: The reactQuery plugin writes suspense, infinite and full-result hooks, following kubb v5. With `hooks`, `suspense: true` adds `useXSuspense` on `useSuspenseQuery`. `infinite` adds an infinite key helper and `infiniteQueryOptions` factory for each query that takes its `queryParam`, and with `hooks` `useXInfinite` and `useXSuspenseInfinite`; `nextParam` and `previousParam` read the next and previous page params from paths in the response, `getNextPageParam` and `getPreviousPageParam` take TypeScript function expressions, and by default pages are counted until an empty one. The run warns when counting pages of a response that isn't an array, and skips, with a warning, an infinite query that would not type-check. `returnType: "full"` resolves queries and mutations to the client's whole result with its status and typed headers; with a client whose `returnType` is `data` it is a config error. Query keys now keep a falsy request body such as `false` or `0`.
- 8b9c117: An array whose `items` allow `null` (`nullable: true`, `x-nullable: true` in Swagger 2.0, `"null"` in a `type` list, `null` among other values in an `enum`, a `oneOf`/`anyOf` member that allows `null`, or an `allOf` whose members all do) is reported as a note at the items, in `generate` and `validate` alike, suggesting the array itself be made nullable if that was meant. It never fails `"strict"` or changes `validate`'s exit code, and the generated types are unchanged. Items that are a `$ref` to a nullable schema are not reported.
  
  A schema whose `type` list holds several types (`[string, integer, "null"]`), one type or only `"null"` now loads instead of failing the run. Several types become a union in which each type keeps its own keywords.
  
  Example data, defaults and extensions that look like a schema (`const`, a `type` list, a numeric `exclusiveMinimum`) are no longer rewritten, so mocks return them as written. A schema with a property named `const` loads instead of failing the run.
  
  Validation reads more of the spec correctly: a shared response whose name starts with `x-` is checked like any other, so a broken `$ref` in it is a spec problem instead of a note, while an `x-*` entry among `paths` or an operation's `responses` is an extension and its content is not checked as a schema. A link's `parameters` and `requestBody` are literal values, so a `$ref` in them is a note.
- ea5d9c2: New `adapter` options from kubb v5's OAS adapter, applied by every plugin: `dateType` (`string`, `date`), `integerType` (`number`, `bigint`), `unknownType` and `emptySchemaType` (`any`, `unknown`), `contentType`, `enums` (`inline`, `root`), `pathParamsCasing` (`camelcase`) and `server: { index, variables }`. With `dateType: "date"` or `integerType: "bigint"` zod coerces, factories return `Date` and `bigint`, handlers and request bodies send exact JSON numbers, and the client revives response values, so the types hold at runtime. The chosen server's URL becomes the client's and handlers' default base URL. `integerType` defaults to `number`, where kubb defaults to `bigint`. A client `bigint` in a JSON body is now sent as a JSON number instead of a string where the engine has `JSON.rawJSON`.
  
  **Breaking:** schemas with no type (`{}`, `additionalProperties: true`, a response or body without a schema) are now `unknown` instead of `any`, in types and zod schemas. Set `adapter.unknownType: "any"` to keep the old output.
  
  An inline JSON body or response that is the same schema as the component whose name it would take (`ListPetsBody`) now uses that component in every plugin, with a note, instead of being renamed to `ListPetsBody_2`. Other name collisions are still spec problems. With `adapter.validate: false` a rename is now printed as a note instead of happening silently, and a repeated operationId prints one note for all its renames. Operations without an operationId whose method and path give the same one are now reported too.

### Patch Changes

- b22bcb4: reactQuery hooks compile with `exactOptionalPropertyTypes`: `useX` failed with TS2352 where the generated file is type-checked, which is with `output.defaultBanner: false` or a custom banner, since the default banner starts with `// @ts-nocheck`. With `hooks`, each query factory now takes the query key type as a second type parameter.
- b22bcb4: reactQuery hooks compile with `plugins.ts.operations: "inline"`: each hook file now declares the operation types it uses instead of importing them from `types.ts`, which does not export them.
  
  A component schema named like something the hook files use themselves, such as `Error`, now gets a `_2` suffix with these settings, in `types.ts` and every file that uses it. The run warns about it, and with `validate: "strict"` it fails.
- b28ac8d: Files that plugins write to different folders import each other by the right relative path. Before, `faker`, `msw` and `zod` files in a subfolder imported the types and factories as if they sat in the output folder itself, so the imports did not resolve.

## 0.3.0

### Minor Changes

- 15b5ed2: `output.barrel: { type: "named" | "all" }` writes an `index.ts` at the output root that re-exports every plugin, so an app imports everything from one place, and each plugin's `output.barrel` (`{ type, nested?, namespace? }` or `false`) sets its own folder barrels. `named` barrels split `export` and `export type`, so they compile under `verbatimModuleSyntax` and `isolatedModules`. A name two files export, a file that exports nothing and a default export are reported, and the first export of a name is kept. The client's barrel now lists the runtime's exports by name, and reactQuery hooks import client functions from their own files, so they work with `client.output.barrel: false`.
- a009b36: The zod plugin writes schemas for each operation, named after its types as in kubb v5: one per parameter (`listPetsQueryLimitSchema`), per parameter group (`listPetsPathSchema`, `listPetsQuerySchema`, `listPetsHeadersSchema`, `listPetsCookiesSchema`), per response status and content type (`listPetsStatus200Schema`, `listPetsStatus200JsonSchema`), per status's response headers, the success and error responses (`listPetsResponseSchema`, `listPetsErrorSchema`) and the request body (`addPetBodySchema`). A text or binary body is a string or `Blob` schema, as the client reads and sends it, and a request body drops read-only properties when its type does. The client plugin's `validator: "zod"`, or per part `{ request, params, response }`, checks a call's body and parameters before anything is sent and the response against its status's schema, throwing a `ValidationError` with each issue's path and message, or returning it as the result's `error` when the call does not throw. `validator` without the zod plugin is a config error.
  
  Request schemas never coerce: with `zod.coercion`, a component that would is also written uncoerced, as `petRequestSchema`. A required body that is left out is rejected, and a status with several content types is checked by the response's `Content-Type`.
  
  The ts type of a status whose body the client reads as text, such as an object schema under `application/xml` or `text/*`, is now `string` rather than the schema's type, and the faker factories and msw handlers for it follow.
  
  Likewise a binary response is now typed `Blob`, and a status with several content types is typed as the union of them, such as `Pet | string` for JSON and XML.
- e871f2d: `defineConfig` also takes an array of named configs, generated in one run (also in `specmint.config.json`), a function that receives the CLI options, or a promise of either. `import { createSpecmint } from "specmint"` runs generation from code: `await createSpecmint(config).build()` returns the files and the spec problems, plugin warnings and notes, and rejects with the message the CLI prints. A failing build rejects with a `BuildError` whose `result` holds what every config produced, and `safeBuild()` resolves with that result and its `errors` instead.
  
  **Breaking:** the `.` export of "specmint" is now this API. The native binding's exports, such as `generate` and `validate`, are gone from "specmint".
- d82384b: `output.format` (`"auto"`, `"prettier"`, `"biome"`, `"oxfmt"`, `"bun"`) and `output.lint` (`"auto"`, `"eslint"`, `"biome"`, `"oxlint"`, `"bun"`) format and lint the written files with the project's own tools, and `output.postGenerate` runs shell commands after them, as in kubb v5. `"auto"` picks the first tool the project's config files or `package.json` name, in kubb's order, and warns when there is none. A failing tool or command fails the run with its output. `--dry-run` lists the files a run would create, change or remove without writing anything or running those passes, and `--reporter json` prints one JSON report per run for CI, described by `report.schema.json`. A run is now skipped only when the generated files still have the bytes it wrote, so a hand-edited generated file is written again.
- cdbcab9: Faker factories take kubb v5's `regexGenerator` (`faker` or `randexp`), `dateParser` (`faker`, `dayjs` or `moment`) and `typeMode` (`inferred`, the default, or `schema`) options, and `seed` also takes an array. **Breaking:** factories now take their overrides as `data?: Partial<T>` (generic in `inferred` mode, so the result shows the overrides' types) instead of a `DeepPartial<T>` that a shallow merge could not honour; pass nested objects whole. Array and scalar factories take the whole value, and a scalar factory returns `null` when passed `null`. Generated dates are now drawn around a fixed reference date, so a seed gives the same dates on every run, and `dayjs` and `moment` format in UTC. A pattern the chosen generator can't produce is a warning with its location. MSW handlers return a response's spec example before faker or given data, set the response headers the spec has examples for, and send each body by its media type (`HttpResponse.text`, `.xml`, `.html`, or `new HttpResponse` for binary) instead of always as JSON (a string given for a status that also has a text or XML body goes out as that); an example that doesn't match its schema (formats, patterns and bounds included) or that handlers can't use, and a header without a usable example, are warnings.
- 22c716a: New `reactQuery` plugin, following kubb v5's `plugin-react-query`: for each GET operation it writes a query key helper, its type and a TanStack Query v5 `queryOptions` factory, and for each POST, PUT, PATCH and DELETE a mutation key helper and a `mutationOptions` factory, all calling the generated client with typed variables, data and errors. `hooks: true` adds `useX` hooks taking TanStack options, including your own `queryKey` or `mutationKey`, and client options. `query` and `mutation` pick the methods and import path, or `false` turns one off. Operations it writes nothing for, such as streaming `text/event-stream` responses, are reported as warnings, and so are queries whose keys look the same, since keys carry no method. It needs the `ts` and `client` plugins.

### Patch Changes

- fab6c3a: randexp patterns whose classes fall outside printable ASCII now generate matching values, and a randexp anchor that input can precede or follow, as in `a(^|-)b`, warns. A header example that is only an `externalValue` warns. A union example is typed against the member that declares the most of its keys.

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
