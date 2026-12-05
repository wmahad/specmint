# specmint

OpenAPI → TypeScript code generator with a Rust core and Node bindings. A port of [kubb](https://kubb.dev), aiming for feature parity with kubb v5 in v1.

| Output                | Purpose                                |
| --------------------- | -------------------------------------- |
| `types.ts`            | Types, enums, operation helpers        |
| `factories.ts`        | Faker `createX()` factories            |
| `handlers.ts`         | MSW handlers (optional Zod via config) |
| `zod.ts`              | Zod schemas                            |

Planned for v1, to match kubb's plugins: HTTP clients (fetch and axios), TanStack Query hooks for React and Vue, SWR hooks, Cypress request helpers, an MCP server generator and Redoc API docs. All of them ship inside the one `specmint` package and are switched on in config.

## Install

```bash
pnpm add -D specmint

# any of these work once installed (bin is on PATH via the package manager)
pnpm specmint
yarn specmint
npx specmint
```

`postinstall` downloads the matching `specmint.<platform>.node` from the GitHub
Release (tag `specmint-v<version>`). No token is needed. If you hit the GitHub
API rate limit, set `GITHUB_TOKEN` (also read: `GH_TOKEN`, `GH_PACKAGES_TOKEN`,
`NODE_AUTH_TOKEN`). In a source checkout, run `pnpm build` instead.

## Config

Looks for, in order: `specmint.config.mts` → `.ts` → `.js` / `.mjs` → `specmint.config.json`.

```ts
import { defineConfig } from "specmint/config";

export default defineConfig({
  input: "https://example.com/openapi.json", // or a local file path
  output: { path: "./src/gen" },
  plugins: {
    ts: true,
    faker: { seed: 2 },
    msw: { parser: "faker" },
  },
});
```

A plugin is off when it's missing or `false`, on with its defaults when `true`, and on with options when an object. `defineConfig`'s types are generated from the Rust config, and a config whose plugin dependency is off, such as `msw: { parser: "faker" }` without `faker`, is a type error in your editor carrying the same message the run would fail with. Option names follow kubb v5 in camelCase (`syntaxType`, `baseURL`, `enum: { type }`, `importPath`); `output.clean` defaults to `false`. The zod plugin writes Zod v4 (`z.uuid()`, `z.iso.datetime({ offset: true })`) and exports `PetSchemaType` types only with `inferred: true`. Full field reference: [`specmint.config.example.mts`](specmint.config.example.mts).

Relative paths in `input`, `output.path` and `cache.dir` resolve from the config file's folder (its parent when the config sits in a `.config/` or `configs/` folder, as in kubb), so specmint reads and writes the same files whichever folder you run it from. Set `root` to resolve them from another folder instead; a relative `root` is itself relative to the config file. URL inputs are left as they are. A spec passed on the command line resolves from the folder you run the command in.

### Operation type names

The ts plugin names each operation's types as kubb v5 does. Factories take the same names (`createListPetsStatus200`, `createListPetsResponse`), and handlers import them. For an operation `listPets`:

| Type                          | kubb v5 (specmint)          | kubb v2 to v4 (specmint before) |
| ----------------------------- | --------------------------- | ------------------------------- |
| A response, per status        | `ListPetsStatus200`, `ListPetsStatusDefault` | `ListPets200`, `ListPetsdefault` |
| The success response          | `ListPetsResponse`          | `ListPetsQueryResponse`, or `MutationResponse` for non-GET |
| The request body              | `ListPetsBody`              | `ListPetsMutationRequest`, or `QueryRequest` for GET |
| Query parameters              | `ListPetsQuery`             | `ListPetsQueryParams`           |
| Path parameters               | `ListPetsPath`              | `ListPetsPathParams`            |
| Header parameters             | `ListPetsHeaders`           | `ListPetsHeaderParams`          |

Inline parameter and error-code enums are named after the type they sit in (`ListPetsQueryStatus`, `ListPetsStatus400ErrorCode`). When an operation type's name is already a schema's, it gets a number (`ListPetsBody2`), and the success response is left out when it would only alias the schema it references, both as in kubb v5.

### MSW handlers

The msw plugin's `parser` picks where a handler's response body comes from:

- `"data"` (default): the handler returns the data you pass it, typed with the ts plugin's types. It imports no factories, so faker can stay off.
- `"faker"`: when you pass no data, the handler falls back to the faker plugin's factory for the success response. faker must be on.

`baseURL` (default `"*"`, any host) is the base URL each handler matches. Every handler also takes `{ baseURL }` as its second argument to set it at runtime. A handler's `.path` always shows the configured `baseURL`, not one passed at runtime. With `handlers: true`, `handlers.ts` also exports two more names: `handlers`, an array of every handler, and `createHandlers({ baseURL })`, which builds that array with a runtime base URL:

```ts
import { setupServer } from "msw/node";
import { createHandlers } from "./src/gen/handlers";

const server = setupServer(...createHandlers({ baseURL: "https://api.example.com" }));
```

URL inputs use ETag caching under `.cache/openapi/`. Auth via
`SPECMINT_BASIC_AUTH='user:password'`. Generation is skipped when the parsed spec
is unchanged and every plugin's files are still there (`--force` overrides).

## CLI

```bash
pnpm specmint                          # or: yarn specmint / npx specmint
pnpm specmint -c config/specmint.config.ts
pnpm specmint ./openapi.yaml --force   # read this spec instead of the config's input
```

| Flag | |
| --- | --- |
| `[input]` | Spec file or URL to read instead of the config's `input` |
| `-c, --config <path>` | Config file. Default: the first of `specmint.config.mts`, `.ts`, `.js`, `.mjs`, `.json` in the current folder |
| `-l, --log-level <level>` | `silent` prints only errors, `info` (default) also prints the files written, `debug` also prints each stage. `RUST_LOG`, when set, wins over this flag |
| `--mode <mode>` | `full` (default), or `types` to skip the plugins that write test data |
| `--plugins <names>` | Comma-separated plugins to run, ignoring the config's on/off switches |
| `--force` | Regenerate even when the spec is unchanged |
| `--timings` | Print how long each stage took |

Or add a script in the consuming app (`"generate-api": "specmint"`) and run
`pnpm generate-api` / `yarn generate-api`.

The Rust CLI, for development and benchmarks, takes the same flags after `generate`, except `-v` (it has `--version` at the top level) and with an extra `--write-schema <path>` that saves the fetched spec. It reads only `specmint.config.json`, which has the same shape as a TS config's default export:

```bash
cargo run -p specmint-cli -- generate --force --timings
cargo run -p specmint-cli -- generate -c specmint.config.json --plugins ts,faker,msw
```

`--mode types` skips the plugins that write test data (faker and msw), even
when they are on in the config. `--plugins` runs exactly the named plugins and
ignores the config's on/off switches; an unknown name is an error.

specmint never switches a plugin on by itself. If a plugin needs one that is off
(faker and msw need ts; msw with `parser: "faker"` also needs faker),
the run stops and says how to fix the config.

## Repository layout

A pnpm workspace with Turborepo on top, and a Cargo workspace for the Rust code.

```
crates/
├── specmint-core/          # pipeline: config → source → adapter → naming → plugins → write
├── specmint-plugin-ts/     # ts plugin (types)
├── specmint-plugin-faker/  # faker plugin (factories)
├── specmint-plugin-msw/    # msw plugin
├── specmint-plugin-zod/    # zod plugin
├── specmint-plugins/       # the built-in plugins in one list
├── specmint-cli/           # Rust CLI, for development and benchmarks
└── specmint-napi/          # Node addon (cdylib)
packages/
└── specmint/        # the npm package users install (bin, config helper, addon loader)
apps/docs/           # docs site (coming in #4)
examples/            # example projects (coming in #7)
benchmarks/          # specmint vs kubb (coming in #9)
```

Each Rust crate has a small private `package.json` whose scripts call cargo, so Turborepo can run and cache them. Each plugin is its own crate with its own `plugins.<name>` config section; core never depends on one. `specmint-plugins` lists them for the CLI and the addon, so they are all compiled into one addon and switched on in config (ADR 0001). A plugin runs after the plugins it depends on: faker needs ts, and msw needs ts and faker.

## Develop

See [CONTRIBUTING.md](CONTRIBUTING.md) for setup and the main commands (`pnpm install`, `pnpm build`, `pnpm test`, `pnpm lint`).

Generated and not committed: `target/`, and in `packages/specmint` the addon files (`*.node`, `index.js`, `index.d.ts`) and tsdown's `dist/`.

## Packaging

- npm package: `specmint` (JS stubs + bin; no `.node`)
- Native binaries: GitHub Release assets on `specmint-v*`, fetched by `postinstall`
- Platforms: `darwin-arm64`, `darwin-x64`, `linux-x64-gnu`, `linux-arm64-gnu`, `win32-x64-msvc`
