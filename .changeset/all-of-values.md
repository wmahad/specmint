---
"specmint": minor
---

A factory for an `allOf` of numbers, strings, booleans, enums or arrays returns one value of the members' shared type, format and bounds, instead of an object: int32 with int64 gives an int32, two enums give a value both have, two arrays give a list whose items fit both, and a union beside another type gives the member that fits. Where every member is nullable and only `null` fits, the value is `null`. An enum's values are not checked against a `pattern` or `format` beside them; the run prints a note about it. When no generated value fits every member, such as a `uuid` with an `email`, the factory returns one that fits the first member and the run prints a warning with the location. These factories take the whole value as their argument, so `null` for a nullable one is returned and no longer replaced by the default.

The factory of an array that contains itself, such as `Tree: Tree[]`, returns `[]` instead of overflowing the stack, and the factory of an object with a property no value can have now compiles.

Two `multipleOf` steps with decimals are merged like whole ones: 0.2 beside 0.3 is `multipleOf: 0.6` in factories and zod schemas, instead of a note that the second cannot be written.
