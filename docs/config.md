# Config

specmint reads the first of `specmint.config.mts`, `.ts`, `.js`, `.mjs` and `.json` in the current folder. `defineConfig` types every option, and [`specmint.config.example.mts`](../specmint.config.example.mts) shows most of them.

| Option | Default | |
| --- | --- | --- |
| `input` | required | The spec, see [Input](#input) |
| `output` | required | Where and how files are written, see [Output](#output) |
| `plugins` | none on | `true`, or an object with the plugin's options |
| `include`, `exclude` | everything | See [Include and exclude](#include-and-exclude) |
| `adapter` | | How the spec is read, see [Type mapping](#type-mapping) |
| `naming` | PascalCase | `case`, `prefix` and `suffix` for `schema` and `operation` names, `enumMember` rules, and `overrides` |
| `cache` | `{ dir: ".cache/openapi" }` | Also `useEtag` and `useContentHash`, both `true` |
| `root` | the config's folder | Folder that relative paths resolve from |
| `name` | | Needed with [several configs](#several-configs) |

A config in a `.config/` or `configs/` folder resolves paths from the parent folder.

## Input

| `input` | Read as |
| --- | --- |
| `"./openapi.yaml"` | A file |
| `"https://example.com/openapi.json"` | A URL |
| `"git+https://github.com/org/api.git#v2.1.0:specs/openapi.yaml"` | A file in a git repository: `git+<repo>#<ref>:<path>` |
| An object, or JSON or YAML text | The spec itself |

- **URLs** are cached by ETag. Set `SPECMINT_BASIC_AUTH='user:password'` for basic auth.
- **Git** uses your own git credentials. `<ref>` is a branch, tag or full commit SHA; leave out `<ref>:` for the default branch.

OpenAPI 3.0 is supported, and Swagger 2.0 is converted to it.

## Output

| Option | Default | |
| --- | --- | --- |
| `path` | required | Output folder |
| `clean` | `false` | Empty the output folder before writing, **your own files included** |
| `barrel` | off | `{ type: "named" }` or `{ type: "all" }` writes a root `index.ts` |
| `extension` | `{ ".ts": "" }` | Extension on relative imports: `".js"` for `nodenext`, or `".ts"` |
| `format` | `false` | `"auto"`, `"prettier"`, `"biome"`, `"oxfmt"` or `"bun"` |
| `lint` | `false` | `"auto"`, `"eslint"`, `"biome"`, `"oxlint"` or `"bun"` |
| `postGenerate` | `[]` | Shell commands to run afterwards: a string or `{ name, command }` |
| `defaultBanner` | `"simple"` | `"full"` adds the spec's source, title and version, `false` writes none |
| `banner`, `footer` | | Your own text, with `{title}`, `{version}` and `{source}` filled in. `banner` replaces the default one, `// @ts-nocheck` included |

The default banner includes `// @ts-nocheck`, so your type checker skips generated files.

Each plugin also takes `output: { path, banner, footer, barrel }`, where only `path` is required. It resolves from the output folder, and `barrel` is `false` or `{ type, nested, namespace }`.

A run is skipped when nothing has changed, formatting and linting included. After editing a formatter's or linter's own config, use `--force`.

## Include and exclude

```ts
include: [{ type: "tag", pattern: "^pet$" }],
exclude: [{ type: "operationId", pattern: /^delete/i }],
```

`type` is `tag`, `operationId`, `path`, `method`, `contentType` or `schemaName`. Filters apply to every plugin.

- A string `pattern` is an unanchored regular expression: `"pet"` also matches `"petType"`.
- `include` keeps the matching operations and the schemas they use. With only `schemaName` entries, it keeps no operations.
- `exclude` by operation keeps every schema. Excluding a schema keeps it when something generated still uses it.
- Patterns use [Rust's regex syntax](https://docs.rs/regex/latest/regex/#syntax), which has no lookaround or backreferences.

## Type mapping

`adapter` options apply to every plugin:

| Option | Default | |
| --- | --- | --- |
| `dateType` | `"string"` | `"date"` types `date-time` values as `Date` and converts them |
| `integerType` | `"number"` | `"bigint"` for `int64` and `uint64` |
| `unknownType` | `"unknown"` | `"any"` for open values such as `{}` |
| `emptySchemaType` | `unknownType` | Type of a body or response without a schema |
| `enums` | `"inline"` | `"root"` lifts inline enums to named ones, such as `PetStatusEnum` |
| `contentType` | all | The one media type to keep |
| `pathParamsCasing` | as in the spec | `"camelcase"` renames path parameters in generated code |
| `server` | | `{ index, variables }` picks the spec's server as the default base URL |
| `discriminator` | `"preserve"` | See [Discriminators](#discriminators) |
| `validate` | `true` | `"strict"` or `false`, see [Validation](validation.md) |

Older JavaScript engines round a response's `bigint` above 2^53, because they don't give `JSON.parse` revivers the source text.

## Discriminators

A `oneOf` or `anyOf` with a discriminator narrows on its tag in every plugin. `adapter.discriminator` picks where the tag goes:

- `"preserve"`: at the union, `(CardPayment & { method: 'card' }) | (WalletPayment & { method: 'wallet' })`
- `"propagate"`: in each member, so the union is `CardPayment | WalletPayment`

## Several configs

`defineConfig` also takes an array, where each config has a unique `name` and its own output folder. In a JS or TS config it also takes a function, which may be async:

```ts
export default defineConfig(({ watch, mode }) => [
  { name: "pets", input: "./pets.yaml", output: { path: "./src/pets" }, plugins: { ts: true } },
  { name: "users", input: "./users.yaml", output: { path: "./src/users" }, plugins: { ts: true } },
]);
```

## Node API

```ts
import { createSpecmint } from "specmint";

const { files, problems, warnings, notes } = await createSpecmint(config, { root: process.cwd() }).build();
```

`build()` rejects when a config fails; with several configs the others still run, and the error's `result` holds every outcome. `safeBuild()` resolves with that result instead, with the failures in `errors`.
