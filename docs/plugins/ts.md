# ts

Writes `types.ts`: a type per schema, and the types of each operation ([names](../type-names.md)). Every other plugin needs it.

| Option | Default | |
| --- | --- | --- |
| `output` | `{ path: "types.ts" }` | |
| `enum.type` | `"asConst"` | `"enum"`, `"constEnum"`, `"literal"` or `"inlineLiteral"` |
| `enum.keyCasing` | `"none"` | `"screamingSnakeCase"`, `"snakeCase"`, `"pascalCase"` or `"camelCase"` |
| `enum.constCasing` | `"camelCase"` | `"pascalCase"`, for the `as const` object |
| `enum.typeSuffix` | `"Key"` | Suffix of the `as const` object's type |
| `syntaxType` | `"type"` | `"interface"` |
| `optionalType` | `"questionToken"` | `"undefined"` or `"questionTokenAndUndefined"` |
| `arrayType` | `"array"` | `"generic"` writes `Array<T>` |
| `operations` | `"export"` | `"inline"` declares operation types in the files that use them, not in `types.ts` |
| `stripReadonly` | `true` | Leave `readOnly` properties out of request bodies |
| `compact` | `true` | Remove blank lines |
| `overrides` | `[]` | Other `enum.type` or `syntaxType` for matching names |

```ts
ts: {
  enum: { type: "enum", keyCasing: "pascalCase" },
  overrides: [{ match: { kind: "schemaName", pattern: "Kind$" }, enum: { type: "literal" } }],
}
```
