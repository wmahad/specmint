---
"specmint": minor
---

The factory of an `allOf` of numbers, strings, booleans, enums or arrays returns one value that fits every member, instead of an object. When the members exclude each other, such as a `uuid` with an `email`, the value fits the first member and the run prints a warning.

Also fixed:

- The factory of an array that contains itself, such as `Tree: Tree[]`, returns `[]` instead of overflowing the stack.
- Two `multipleOf` steps with decimals are merged: 0.2 beside 0.3 is `multipleOf: 0.6`.
