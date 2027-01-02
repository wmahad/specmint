# vueQuery

Writes TanStack Query keys and options for Vue into `hooks/`, and hooks with `hooks: true`. Needs `ts`, `client`, and `vue` 3.3 and `@tanstack/vue-query` 5.80 or later in your project.

```ts
const petId = ref(1);
const { data } = useGetPetById({ path: () => ({ petId: petId.value }) });
```

| Option | Default | |
| --- | --- | --- |
| `output` | `{ path: "hooks" }` | |
| `hooks` | `false` | Write `useGetPetById` and `useAddPet` |
| `infinite` | `false` | See [Infinite queries](react-query.md#infinite-queries) |
| `query`, `mutation` | `GET`; `POST`, `PUT`, `PATCH`, `DELETE` | `false`, or `{ methods, importPath }` |
| `queryKey`, `mutationKey` | | See [Keys](react-query.md#keys) |
| `customOptions` | | See [Shared options](react-query.md#shared-options) |
| `returnType` | `"data"` | `"full"` resolves to `{ status, data, headers, ... }` |

There is no `suspense`: await the `suspense()` function a query hook returns.

## Reactive parameters

`path`, `query`, `headers`, `cookies` and `body` each take a value, a ref or a getter, and so do the options as a whole. The query refetches when one changes.

```ts
useQuery(getPetByIdQueryOptions(() => ({ path: { petId: petId.value } })));
```

Key helpers take plain values: `getPetByIdQueryKey({ path: { petId: petId.value } })`. A hook's own `queryKey` is a computed ref.

## With reactQuery

Both write the same names into `hooks/`, so give one another folder, and leave it out of a root barrel:

```ts
vueQuery: { output: { path: "vue-hooks", barrel: false } }
```
