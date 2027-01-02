# swr

Writes `useSWR` hooks for queries and `useSWRMutation` hooks for mutations into `hooks/`. Needs `ts`, `client`, and `swr` 2.2.1 or later in your project. With `reactQuery` also on, give `swr` its own `output.path`.

```ts
const { data, error } = useGetPetById({ path: { petId: 1 } });

const { trigger } = useAddPet();
await trigger({ body: { name: "Rex", photoUrls: [] } });
```

| Option | Default | |
| --- | --- | --- |
| `output` | `{ path: "hooks" }` | |
| `query`, `mutation` | `GET`; `POST`, `PUT`, `PATCH`, `DELETE` | `false`, or `{ methods, importPath }` |
| `queryKey`, `mutationKey` | | `{ preset, prefix, template }`, as in `reactQuery` |
| `customOptions` | | `{ importPath, name }`, as in `reactQuery` |
| `returnType` | `"data"` | `"full"` resolves to `{ status, data, headers, ... }` |

## Hook options

```ts
useGetPetById(
  { path: { petId: petId ?? 0 } },
  { shouldFetch: petId !== undefined, immutable: true, query: { keepPreviousData: true } },
);
```

| Option | |
| --- | --- |
| `query`, `mutation` | SWR's own options |
| `client` | Client options such as `baseURL` |
| `shouldFetch` | `false` sends no request. A mutation's `trigger` throws |
| `immutable` | Queries only. Cached data is not refetched by itself |

To refetch a query, pass its key to SWR: `mutate(getPetByIdQueryKey({ path: { petId: 1 } }))`.

Keys carry neither headers nor the base URL, so calls that differ only in those share a cache entry: if that changes the data, give each its own `SWRConfig` with a `provider`.
