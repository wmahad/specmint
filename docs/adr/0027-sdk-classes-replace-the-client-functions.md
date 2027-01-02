# SDK classes replace the client functions

`plugins.client.sdk: { mode, name, naming }` writes classes whose methods make the calls the client functions make, as kubb v5's `plugin-fetch` does with its `sdk` option. The functions are not written beside them. We chose this over writing both because a function calls the one shared `client` while a method calls its instance's, and two ways to call each operation, with different configs, would be easy to mix up. Two named configs write both.

## Consequences

- `mode: "tag"`, the default, writes one class per tag, and with `name` a root class that builds each of them from one config. `mode: "flat"` writes one class, named by `name` or else `Sdk`. Without `name`, tag mode writes no root class, as in kubb.
- A method takes the same options and returns the same result as the function would, for every `returnType` and `validator`, since both print the same call.
- A class's constructor takes a `ClientConfig` and makes its own client with `createClient`, so base URL, headers, `auth`, `transport` and `options` belong to the instance, and a call's own `client` wins over it. An instance starts from the base URL `baseURL` or `adapter.server` put in `config.ts`, and not from what `client.setConfig` changed on the shared client. kubb drops the configured base URL there.
- With `importPath` the module exports `createClient`, `ClientConfig` and `ClientInstance` in place of `client`, so the constructor takes whatever config the user's client takes.
- An operation goes in the class of its first tag, as in kubb, so each has one method. Operations without a tag go in `ApiClient`.
- Tags that name one class, such as `pet` and `Pet`, share it, as in kubb, and the run warns. Every other clash follows ADR 0003: a method, class or property whose name is taken, `constructor` and the private `client` included, gets a number and a spec problem. Methods are compared within one class. The root class is named by the config, so a tag's class gives way to it, and a `name` the runtime or the barrel takes is a config error.
- `naming` holds one `{ case, prefix, suffix }` rule for each of kubb's resolver functions: `className` (the root, flat and untagged classes), `groupName` (a tag's class, with the suffix `Client`) and `propertyName`. Methods follow the client's own `naming` and `overrides`. Files take the camelCase class name.
- `output.path` may be one `.ts` or `.mts` file in flat mode only, held to ADR 0011's rules for paths and shared files. A plugin that writes one file has no folder barrel (ADR 0025); the root barrel lists the file and the runtime's public exports.
- A hook plugin calls the client functions, so one that is on together with `sdk` is a config error that names the fixes, and a type error in `defineConfig`.
