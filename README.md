# specmint

Generate TypeScript from an OpenAPI spec: types, Zod schemas, a typed client, React Query hooks, Faker factories and MSW handlers. The core is written in Rust, and options and output follow [kubb](https://kubb.dev) v5.

## Install

```bash
pnpm add -D specmint   # or npm i -D specmint, yarn add -D specmint
```

Needs Node 22.18 or newer.

## Use

Create `specmint.config.ts`:

```ts
import { defineConfig } from "specmint/config";

export default defineConfig({
  input: "https://example.com/openapi.json",
  output: { path: "./src/gen" },
  plugins: {
    ts: true,
    zod: true,
    client: { baseURL: "https://api.example.com" },
    reactQuery: { hooks: true },
  },
});
```

`input` is a URL, a file path, a file in a git repository, or the spec itself ([all forms](https://github.com/wmahad/specmint/blob/main/docs/config.md#input)).

Then run:

```bash
pnpm specmint          # or npx specmint, yarn specmint
pnpm specmint --watch  # generate again when the config or a local spec changes
```

And call your API:

```ts
import { getPetById } from "./gen/clients";

const { data } = await getPetById({ path: { petId: 1 } });
```

## Plugins

Everything ships in the one package. A plugin is off until you set it to `true` or give it options.

| Plugin | Writes | Needs |
| --- | --- | --- |
| [`ts`](https://github.com/wmahad/specmint/blob/main/docs/plugins/ts.md) | `types.ts`: types and enums | |
| [`zod`](https://github.com/wmahad/specmint/blob/main/docs/plugins/zod.md) | `zod.ts`: Zod v4 schemas | `ts` |
| [`client`](https://github.com/wmahad/specmint/blob/main/docs/plugins/client.md) | `clients/`: fetch or axios functions | `ts` |
| [`reactQuery`](https://github.com/wmahad/specmint/blob/main/docs/plugins/react-query.md) | `hooks/`: TanStack Query options and hooks | `ts`, `client` |
| [`vueQuery`](https://github.com/wmahad/specmint/blob/main/docs/plugins/vue-query.md) | `hooks/`: TanStack Query options and hooks for Vue | `ts`, `client` |
| [`faker`](https://github.com/wmahad/specmint/blob/main/docs/plugins/faker.md) | `factories.ts`: `createX()` test data | `ts` |
| [`msw`](https://github.com/wmahad/specmint/blob/main/docs/plugins/msw.md) | `handlers.ts`: MSW request handlers | `ts` |

SWR, Cypress, an MCP server and Redoc are planned.

## Docs

- [Config](https://github.com/wmahad/specmint/blob/main/docs/config.md): input, output, filters, type mapping, several configs, the Node API
- [CLI](https://github.com/wmahad/specmint/blob/main/docs/cli.md): flags, watch mode, `specmint validate`
- [Validation](https://github.com/wmahad/specmint/blob/main/docs/validation.md): what is checked in your spec
- [Type names](https://github.com/wmahad/specmint/blob/main/docs/type-names.md): how operation types are named
- [Example config](https://github.com/wmahad/specmint/blob/main/specmint.config.example.mts) and [changelog](https://github.com/wmahad/specmint/blob/main/packages/specmint/CHANGELOG.md)

## Contributing

See [CONTRIBUTING.md](https://github.com/wmahad/specmint/blob/main/CONTRIBUTING.md). Licensed under [MIT](https://github.com/wmahad/specmint/blob/main/LICENSE).
