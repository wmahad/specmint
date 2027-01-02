# reactQuery

Writes TanStack Query keys and options into `hooks/`, and hooks with `hooks: true`. Needs `ts`, `client`, and `@tanstack/react-query` in your project.

```ts
const { data } = useGetPetById({ path: { petId: 1 } });
```

| Option | Default | |
| --- | --- | --- |
| `output` | `{ path: "hooks" }` | |
| `hooks` | `false` | Write `useGetPetById` and `useAddPet` |
| `suspense` | `false` | Also write `useGetPetByIdSuspense`. Needs `hooks` |
| `infinite` | `false` | See [Infinite queries](#infinite-queries) |
| `query`, `mutation` | `GET`; `POST`, `PUT`, `PATCH`, `DELETE` | `false`, or `{ methods, importPath }` |
| `queryKey`, `mutationKey` | | See [Keys](#keys) |
| `customOptions` | | See [Shared options](#shared-options) |
| `returnType` | `"data"` | `"full"` resolves to `{ status, data, headers, ... }` |

Without `hooks`, use the options directly: `useQuery(getPetByIdQueryOptions(...))`.

## Infinite queries

```ts
infinite: { queryParam: "cursor", nextParam: "meta.next", initialPageParam: null }
```

Writes `getPetsInfiniteQueryOptions` and `useGetPetsInfinite` for each query that takes `queryParam` (default `"id"`).

- `nextParam` and `previousParam` are paths into the response. For more control, `getNextPageParam` and `getPreviousPageParam` take a function expression as a string.
- Without them, pages count up from `initialPageParam` (default `0`) until one is an empty array.

## Keys

```ts
queryKey: { prefix: "petstore", preset: "operationId" }
// ['petstore', { operationId: 'getPetById', params }]
mutationKey: { template: ["{operationId}", "{default}", "v2"] }
// ['addPet', { url: '/pet' }, 'v2']
```

`preset` is `"url"` (default) or `"operationId"`, `prefix` is one entry or a list, and `"{default}"` in a `template` is where the preset's entries go. Entries after it in a query key stop `invalidateQueries` from matching every call of an operation.

Keys carry neither headers nor the base URL. If those change the data, use a separate `QueryClient` or your own `queryKey`.

## Shared options

```ts
customOptions: { importPath: "./useCustomHookOptions" }
```

Passes every hook's options through a hook of yours. The first run writes a typed starter file to edit, and later runs never overwrite it:

```ts
const options: Partial<HookOptions> = {
  useGetPetById: { staleTime: 60_000 },
};
```

A call's own options win. `importPath` is relative to the hooks folder, and `name` (default `useCustomHookOptions`) is the function it exports.
