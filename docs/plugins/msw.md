# msw

Writes `handlers.ts`: an [MSW](https://mswjs.io) handler per operation. Needs `ts`, the `faker` plugin with `parser: "faker"`, and `msw` in your project.

| Option | Default | |
| --- | --- | --- |
| `output` | `{ path: "handlers.ts" }` | |
| `parser` | `"data"` | `"faker"` answers with a factory's data when you pass none |
| `baseURL` | `"*"` | Base URL to match; `"*"` is any host |
| `handlers` | `false` | Also write `handlers` and `createHandlers({ baseURL })` |
| `naming`, `overrides` | suffix `Handler` | `case`, `prefix` and `suffix` of handler names |

A response example in the spec that fits its schema is used before either `parser`.

With `handlers: true`:

```ts
import { setupServer } from "msw/node";
import { createHandlers } from "./src/gen/handlers";

const server = setupServer(...createHandlers({ baseURL: "https://api.example.com" }));
```

Each handler also takes `{ baseURL }` as its second argument.
