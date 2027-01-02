# specmint

specmint turns an OpenAPI spec into TypeScript files that apps and tests use: types, test-data factories, mock request handlers, validation schemas and a client.

## Language

**Spec**:
The OpenAPI or Swagger 2.0 document specmint reads, from a local file, a URL, a file in a git repository, or the config itself as a string or object.
_Avoid_: schema (that word means one schema inside the spec), API definition

**Parsed spec**:
specmint's own model of a spec after reading it, which every plugin reads from.
_Avoid_: IR, AST, model

**Plugin**:
A built-in part of specmint that writes one kind of output file from the parsed spec, switched on or off in the config.
_Avoid_: emitter, generator, extension

**Barrel**:
An `index.ts`, written by core, that re-exports generated files so an app can import them from one place. A plugin that writes a folder has one there, and may have one in each subfolder, unless its barrel is turned off; a plugin that writes a single file has none of its own. The root barrel, at the output root, re-exports across plugins and is off unless asked for.
_Avoid_: index file, entry point

**Plugin dependency**:
A plugin that another plugin needs switched on, because the second plugin's output imports the first one's.
_Avoid_: requirement, peer

**Factory**:
A generated function that returns realistic fake data for one schema, for use in tests and mocks.
_Avoid_: mock, fixture, builder

**Paginated list**:
An object schema with exactly one array property and pagination counters (count, page, page size, page count or offset) beside it or nested below it, whose factory keeps the counters in line with the list.
_Avoid_: page response, envelope

**Banner**:
The text core writes at the top of every generated file: the default banner that `output.defaultBanner` picks, or the user's own `banner` when one is set.
_Avoid_: header, notice, frame

**Footer**:
The user's text core writes at the bottom of every generated file, after the plugin's content.
_Avoid_: trailer

**Import extension**:
The extension core writes on every relative import in generated files, set by `output.extension`: none by default, `.js` or `.ts`.
_Avoid_: module suffix, file extension

**Handler**:
A generated MSW request handler that answers one operation with the data a test passes. With none passed it sends the spec's example, or else what the msw plugin's `parser` falls back to: nothing for `data`, a factory's fake data for `faker`.
_Avoid_: mock, stub, route

**Client**:
The generated functions that call the API, one per operation, with typed parameters and typed results, plus the small runtime they send requests through, unless a custom client takes the runtime's place. With the client's `sdk` option the functions are methods of SDK classes instead.
_Avoid_: API wrapper, fetcher

**SDK class**:
A generated class whose methods call the API, written in place of the client functions: one per operation tag, or one with every operation. Each instance builds its own client from the config it is given.
_Avoid_: service, controller, API class

**Root class**:
The SDK class that holds one instance of each tag's class as a property, all made from one config.
_Avoid_: facade, entry point

**Streaming operation**:
An operation whose success response arrives item by item, as server-sent events or JSON Lines. With the client's `streaming` option its function returns a generator of typed items.
_Avoid_: subscription, live query

**Transport**:
The part of the client's runtime that sends a request over the network and hands back the response, fetch by default or axios, set by `transport`.
_Avoid_: adapter, HTTP client, driver

**Custom client**:
A client module the user writes and names with `importPath`, which the generated functions call in place of the runtime specmint writes.
_Avoid_: bring-your-own client, client adapter, custom runtime

**Hook plugin**:
A plugin that writes query library code on top of the client, such as reactQuery, built on the hook core that decides which operations are queries or mutations and how their keys and names look.
_Avoid_: query plugin, framework plugin

**Query**:
An operation a hook plugin reads with a cached query: a key helper, a query options factory and, with hooks, a `useX` hook. GET by default.
_Avoid_: fetcher, loader

**Suspense query**:
A variant of a query whose hook suspends the component until the data is there, for use inside a Suspense boundary, so the data is never undefined.
_Avoid_: blocking query, eager query

**Infinite query**:
A variant of a query that reads a list page by page, sending each page's param in one query parameter and finding the next page's param from the page before it, or by counting pages.
_Avoid_: paginated query, pager

**Full result**:
Everything a client call resolves to: the status, the headers, the body and the raw request and response. A hook plugin returns it in place of the body when its `returnType` is `full`.
_Avoid_: raw response, envelope

**Mutation**:
An operation a hook plugin runs on demand: a key helper, a mutation options factory and, with hooks, a `useX` hook. POST, PUT, PATCH and DELETE by default.
_Avoid_: action, command

**Type guard**:
A generated `isPet` function that says whether a value passes a schema and narrows the value's type when it does, with its `assertPet` partner, which throws the validation error instead.
_Avoid_: validator, predicate, checker

**Filter**:
An `include` or `exclude` entry, `{ type, pattern }`, that picks which operations and schemas every plugin generates.
_Avoid_: rule, selector, match

**Operation tag**:
A name in an operation's `tags` list, which groups operations in the spec. Written "tag" where only operations are meant.
_Avoid_: group, category

**Tag**:
The value of a union's discriminator property that picks one member, from the discriminator's mapping or the member's schema name.
_Avoid_: discriminator value, kind, type

**Spec problem**:
Something wrong in a spec that specmint can still read, such as a duplicate operationId or a `$ref` to a missing component, with where in the spec it is. Generate reports it as a warning; `specmint validate` reports it as an error.
_Avoid_: diagnostic, issue, validation error

**Note**:
Something in a spec worth knowing that isn't wrong, such as a `$ref` inside example data that OpenAPI treats as literal, with where in the spec it is. It is printed but never fails a run or changes an exit code.
_Avoid_: info, hint, lint

**Output pass**:
A step run over the output folder or from the project root after the files are written: the formatter (`output.format`), the linter (`output.lint`) and each `output.postGenerate` command. A dry run runs none.
_Avoid_: hook, post-processing step

**Dry run**:
A run with `--dry-run`, which reports each file as created, changed, unchanged or removed and writes nothing.
_Avoid_: preview, plan, check

**Watched file**:
A file whose save makes `--watch` generate again: the config file, and every config's spec when it is a local file.
_Avoid_: watch target, dependency

**Platform package**:
The npm package that holds the native binary for one platform, such as `@specmint/linux-x64-musl`. `specmint` lists every platform package as an optional dependency, so npm installs only the one that matches.
_Avoid_: binary package, native package, prebuild

**Changeset**:
A file in `.changeset/` that a PR adds to say how it bumps `specmint` and what its changelog line is. Merging the Version Packages PR turns the pending changesets into a version and a `CHANGELOG.md` entry.
_Avoid_: release note, version file
