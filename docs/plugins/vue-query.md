# vueQuery

Writes TanStack Query v5 key helpers, query and mutation factories and, with `hooks`, `useX` hooks for Vue. Needs the `ts` and `client` plugins, Vue 3.3 and `@tanstack/vue-query` 5.80 or later.

| Option | Default | Note |
| --- | --- | --- |
| `output.path` | `"vue-hooks"` | A folder, one file per operation |
| `hooks` | `false` | Adds `useGetPetById` and `useAddPet` |
| `query` | `{ methods: ["GET"] }` | `false` writes no queries; `importPath` replaces `@tanstack/vue-query` |
| `mutation` | `{ methods: ["POST", "PUT", "PATCH", "DELETE"] }` | As `query` |
| `queryKey`, `mutationKey` | `{ preset: "url" }` | `preset`, `prefix` and `template` change the keys |
| `infinite` | `false` | `{ queryParam, initialPageParam, nextParam, … }` adds infinite queries |
| `customOptions` | none | `{ importPath, name }` of your hook for shared options |
| `returnType` | `"data"` | `"full"` returns the client's whole result |

There is no `suspense` option: await the `suspense()` function a query returns.

## Reactive parameters

Pass a ref or getter for `path`, `query`, `headers`, `cookies` or `body`, or one for all options. The query refetches when it changes.

```ts
const petId = ref(1);

const { data, queryKey } = useGetPetById({ path: () => ({ petId: petId.value }) });
const same = useQuery(getPetByIdQueryOptions(() => ({ path: { petId: petId.value } })));
```

Key helpers take plain values:

```ts
queryClient.invalidateQueries({ queryKey: getPetByIdQueryKey({ path: { petId: petId.value } }) });
```

## With reactQuery

Both can be on. They export the same names, so leave one out of the root barrel with `output: { path: "vue-hooks", barrel: false }`.
