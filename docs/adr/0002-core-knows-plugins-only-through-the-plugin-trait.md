# Core knows plugins only through the Plugin trait

Core never names a plugin. Each plugin owns its name, reads its own section of the config's `plugins` object (core treats a section as opaque JSON) and reports the files it writes. Whether a plugin is on is the same rule for every plugin, so core applies it: a section that is missing or `false` is off, `true` or an options object is on. Plugins read only the parsed spec, never the raw spec, so naming, cycle and nullability rules stay the same for every plugin. We chose this so adding a plugin never needs a change in core, which matters because kubb's plugin list (clients, query hooks, cypress, mcp, redoc) is still to come.

## Consequences

- The registry orders plugins by their plugin dependencies and otherwise keeps registration order, so a plugin only moves later when a dependency forces it.
- Every registered plugin checks its options (`check_options`) on every run, even when `--plugins` or `--mode` leaves it out, so a typo in any section still fails the run.
- specmint never switches a plugin dependency on by itself. When one is off, the run stops and the error names the fix. Fix hints name options by their path (`set plugins.msw.parser to "data"`), so they read the same in every config format.
- Each plugin owns the names of what it writes. The ts plugin owns the operation type names and its file's import path; the faker and msw plugins import those names from it rather than rebuilding them. Core keeps only the naming shared by all plugins (schema, enum-member and operation names), applied through one `Naming` resolver: plugins ask it for names and never choose casing themselves.
- Each plugin describes its options as a JSON Schema (`options_schema`), so the config types are generated without core naming a plugin (ADR 0012).
- Every plugin's `output` option has one shape (`PluginOutput`), so core reads `output.banner` and `output.footer` from any plugin's section and frames that plugin's files, without the plugin doing anything.
- `run_plugin` runs one plugin on a parsed spec in memory, ignoring its on/off switch and its dependencies. It is the surface for testing a plugin.
