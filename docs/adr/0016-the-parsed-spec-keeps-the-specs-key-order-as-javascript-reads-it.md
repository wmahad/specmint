# The parsed spec keeps the spec's key order, as JavaScript reads it

kubb reads a spec into plain JavaScript objects, so its output follows the order the spec writes its schemas, properties, paths, responses and content types in. A JavaScript object lists integer-like keys first, in ascending order, and every other key in the order it was written, so kubb lists a response's status codes `200`, `400`, then `default` whatever order the spec gives them in.

The parsed spec does the same. serde_json is built with `preserve_order`, so the spec's maps keep their order on the way to openapiv3, whose maps are `IndexMap`s. Before deserializing, every object's integer-like keys move to the front in ascending order, as JavaScript would put them. The order holds for a spec file, an inline spec and a spec object alike.

## Consequences

- Output order changes for every spec whose keys were not alphabetical: properties, schemas, operations, responses and content types follow the spec instead of being sorted.
- The first content type a spec lists for a request body is the default `contentType` in `<Op>Options`, as in kubb.
- A duplicate operationId is reported where it repeats, because the first one is the one the spec writes first.
- The generated config schema lists properties in the order the Rust config types declare them.
