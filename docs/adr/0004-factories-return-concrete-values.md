# Factories return concrete values

Factories exist for tests, so they favour predictable, usable data over mirroring every OpenAPI nuance, following kubb v5's faker plugin where it has a rule.

## Consequences

- A factory always returns a concrete value. `nullable`, optional properties and `{ type: null }` union members shape the types, never whether a factory returns `null` or leaves a property out.
- `faker.seed(seed)` runs once at module scope: runs are reproducible, and each call still returns different data.
- Overrides apply shallowly (`DeepPartial` at the top, nested objects replace), so a `oneOf`/`anyOf` arm is never mixed with another. `applyOverrides` gets the factory's declared type, because `defaults` narrows to its initializer and would reject `null` overrides on a nullable type. Factories for a TypeScript `enum` cast their literals, since an enum does not accept its values as string literals.
- The `locale` option imports that locale's faker instance as `faker` (`de` → `fakerDE`, as in kubb). Unlike kubb's free string, it is a fixed list of the locales @faker-js/faker 10 exports, so an unknown locale is a config error. `base` is left out because it has no names or addresses. A locale that faker adds later needs a specmint release.
- A `$ref` or array of refs calls the other factory instead of inlining it.
- `--mode types` skips the faker and msw plugins and never cleans the output folder, so it doesn't wipe the factory and handler files a full run wrote.
