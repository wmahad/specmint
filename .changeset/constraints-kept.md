---
"specmint": patch
---

Limits written on a schema are kept or reported:

- zod schemas check `multipleOf`, as in `z.int().multipleOf(3)`. They ignored it before, so values that break it are now rejected. Factories keep to it for integers mapped to `bigint` too.
- An integer with a fractional limit (`minimum: 2.5`) or one beyond 64 bits (`maximum: 18446744073709551615`, common on `uint64`) is typed `number` instead of `unknown`, and its zod schema accepts integers again.
- In a spec that uses 3.1 type lists, `type: [string, integer]` beside an `allOf` that only describes or limits is `string | number` instead of `unknown`.
- New notes for limits no value satisfies together (`minLength: 5` with `maxLength: 2`), for a limit beside `oneOf` or `anyOf`, which generated code does not check, and for array items that are nullable through an `allOf` with a member that has no type.
