# specmint

## 0.2.0

Not published to npm: the release waited on a macOS runner that never started. These changes first ship in 0.3.0.

### Minor Changes

- 85a3d42: The client writes a function for every HTTP method except TRACE and sends request bodies by media type. Binary bodies and files are typed `Blob`, and recursive request types no longer crash the run with `stripReadonly`.
- f4b3bcc: No two declarations share a name in an output file. A collision gets a `_2` suffix in every plugin, and both `generate` and `validate` report it as a spec problem. Factory names now take the faker naming case. Breaking: factory names that differed only by case now follow the faker naming case (for example `create_Date` becomes `createDate`), and names that collide get a `_2` suffix, so imports of those names change.

### Patch Changes

- ff2fa67: zod: `importPath: "zod/mini"` output uses zod/mini's functional forms (`z.optional`, `z.nullable`, `z.catchall`, `.check(...)`), so it loads and type-checks. Cycle types that reach a TypeScript `enum` match their zod schema, and a reference to a nullable `asConst` or `enum` enum keeps `| null` in types.ts wherever it is written. A `oneOf` member that is nullable or an `allOf` of objects is now strict, a nullable `allOf` part is merged, and a member left open because it is recursive or cannot be merged is reported once. An `allOf` member whose parts are all nullable keeps `null`. An object with `additionalProperties` beside `properties` gets an index signature that TypeScript accepts, with a warning when a property type widens it.

## 0.1.0

### Minor Changes

- aca85c8: First public version. The native binary installs from one npm package per platform, listed as optional dependencies, with a musl binary for Alpine and other musl Linux.
