---
"specmint": minor
---

ts: the `enum` option takes kubb v5's `type` values `constEnum` and `inlineLiteral` beside `asConst`, `enum` and `literal`, plus `constCasing`, `typeSuffix` and `keyCasing`. New `optionalType` (`questionToken`, `undefined`, `questionTokenAndUndefined`), `arrayType` (`array`, `generic`) and `operations` (`export`, `inline`) options. With `operations: "inline"`, factories, handlers and client functions declare the operation types they use locally instead of importing them. Under `enum.type: "literal"` inline parameter and error-code enums are now literal types, as in kubb, instead of TypeScript enums. Factories cast enum picks with `Extract<…>`, so they type-check with `exactOptionalPropertyTypes`.

**Breaking:** with `enum.type` `enum` or `constEnum`, an unset `keyCasing` is now `none`, as in kubb, so members are named by their raw values (`'in-progress' = 'in-progress'`, not `InProgress`). Set `enum.keyCasing: "pascalCase"` or `naming.enumMember` to keep cased names. Negative numbers keep their sign when keys are cased (`Minus1`), and a `__proto__` value or property is written as a computed key.
