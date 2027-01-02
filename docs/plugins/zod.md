# zod

Writes `zod.ts`: a Zod v4 schema per schema and operation type, with the spec's constraints as checks. Needs `ts`, and `zod` in your project.

| Option | Default | |
| --- | --- | --- |
| `output` | `{ path: "zod.ts" }` | |
| `inferred` | `false` | Also export types such as `PetSchemaType` |
| `typeGuards` | `false` | Write `isPet(value)` and `assertPet(value)`; `{ is: false }` or `{ assert: false }` leaves one out. Zod 4.6 or later |
| `coercion` | `false` | `true`, or `{ dates, strings, numbers }`. `dates` needs `adapter.dateType: "date"` |
| `oneOfType` | `"union"` | `"xor"` writes `z.xor([...])` |
| `mini` | `false` | Write for `zod/mini` |
| `importPath` | `"zod"`, or `"zod/mini"` with `mini` | Module to import `z` from |
| `compile` | `false` | `true` or `{ strict: true }` wraps schemas in `z.compile`. Zod 4.5 or later |
| `guidType` | `"uuid"` | `"guid"` |
| `regexType` | `"literal"` | `"constructor"` writes `new RegExp(...)` |
| `naming` | suffix `Schema` | `case`, `prefix` and `suffix` of schema names |

- **Unions:** a `oneOf` or `anyOf` with a discriminator becomes `z.discriminatedUnion` where Zod allows it. The object members of any other `oneOf` are strict, so unknown keys fail; `oneOfType: "xor"` keeps them as declared.
- **`compile`:** schemas Zod cannot compile, such as recursive ones, are left as they are, with a warning. Where a content security policy blocks `new Function`, use `true`, not `{ strict: true }`.
- A constraint that cannot be written is reported as a note.
