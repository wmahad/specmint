---
"specmint": patch
---

reactQuery writes the infinite query when `nextParam` or `previousParam` reads a value of the page query parameter's own type and that type is an `allOf` around a nullable enum or union, or a list, map or object holding an `allOf` around a nullable schema. Before, it skipped the query and warned that the parameter does not accept the value.
