# Unconstrained schemas are typed unknown

A schema that allows any value (a bare `{}`, a value with no type, `additionalProperties: true`) is `unknown` in types and `z.unknown()` in zod, and so is a response or body without a schema. TypeScript then makes the caller check the value before using it, where `any` switches type checking off for it and for everything read from it. It is also kubb v5's default, so an app switching from kubb keeps its types ([ADR 0003](0003-generated-types-follow-kubb.md)).

## Consequences

- kubb v5's OAS adapter options pick the type: `adapter.unknownType` (`"unknown"` by default, or `"any"`) covers open values, and `adapter.emptySchemaType` covers a schema, response or body that declares nothing. Unset, `emptySchemaType` follows `unknownType`, as in kubb.
- `unknownType: "any"` gives the `any` that earlier releases wrote. Code that read through such a value needs that setting or a check, so the change is breaking.
