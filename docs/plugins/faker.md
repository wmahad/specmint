# faker

Writes `factories.ts`: a `createPet()` factory per schema and operation type. Needs `ts`, and `@faker-js/faker` in your project, plus `dayjs`, `moment` or `randexp` if you choose one below.

```ts
const pet = createPet({ name: "Rex" });
```

| Option | Default | |
| --- | --- | --- |
| `output` | `{ path: "factories.ts" }` | |
| `seed` | `2` | A number or an array of numbers |
| `locale` | `"en"` | Any faker 10 locale, such as `"de"` or `"de_AT"` |
| `dateParser` | `"faker"` | `"dayjs"` or `"moment"` formats date strings |
| `regexGenerator` | `"faker"` | `"randexp"` generates `pattern` strings |
| `typeMode` | `"inferred"` | `"schema"` types what object factories return as the schema's type |
| `naming`, `overrides` | prefix `create` | `case`, `prefix` and `suffix` of factory names |
