# Generated types follow kubb's output

specmint is a drop-in replacement for kubb, so the ts plugin writes what kubb writes even where another shape would be defensible: apps switching over must not need code changes.

## Consequences

- Unconstrained schemas (a bare `{}`, a value with no type) become `any`, not `unknown` or `Record<string, unknown>`, which break spreads and indexing in app code.
- A single-member `allOf` flattens to its member; adjacent object members merge into one shape so factories see no gaps.
- A `oneOf` with a discriminator writes each mapped arm as `(Arm & { tag: 'value' })`, in mapping order for stable output. An arm the mapping leaves out uses its schema name as the tag. OpenAPI 3.1 `const` tags are required literals, so TypeScript narrows on them.
- `{ enum: [null] }` is `null`; an enum that includes `null` drops it and becomes nullable.
- Schema names that are already valid identifiers are kept, so acronyms survive (`HTTPHeader`, not `HttpHeader`). Enum member names follow kubb's rules: digit-leading keys get the type name as a prefix, SCREAMING_SNAKE keys stay as they are.
- Enums default to kubb's `asConst` style: a camelCase `const` object with raw values as keys and a `<Type>Key` type, which every reference and factory uses. A `const` schema stays a literal type, as in kubb. Inline query-parameter and error-code enums get the same object, as kubb's named inline enums do. A nullable enum's `Key` type has no `null`; properties and aliases that reference it add `| null`, array items don't, following kubb's `ast.ref.mergeSchema`.
- `syntaxType: "interface"` applies to object schemas only; unions, intersections and nullable objects stay `type`.
- `readOnly` properties are stripped only from request bodies. A request body that refs a component expands objects to strip them, but keeps enum and primitive aliases (`LanguageEnum[]`), since expanding those broke assignability. Response shapes leave out `writeOnly` properties of inline objects, while `$ref`s stay as they are so a component keeps its write fields where it is used as input.
- Array items lose their own root `nullable` (`string[]`, not `(string | null)[]`), as kubb does (#127).
- A union inside an array is parenthesised at the array: `(A | B)[] | null`.
- Operation types take kubb v5's names, from `@kubb/kit`'s `resolverOperationParams` and `resolverOperationResponse`: `<Op>Status<code>` (`Status200`, `Status4xx`, `StatusDefault`, cased by core's `Naming`), `<Op>Response`, `<Op>Body`, `<Op>Path`, `<Op>Query` and `<Op>Headers`, the same for GET and other methods. Schema names are reserved first, so an operation type or inline enum whose name is taken gets the next free number (`<Op>Body2`), and the `<Op>Response` alias is left out when the operation's responses reference the schema of that name, as kubb's renamer and `plugin-ts` do.
