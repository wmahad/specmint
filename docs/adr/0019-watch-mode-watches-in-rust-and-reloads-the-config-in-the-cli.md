# Watch mode watches in Rust and reloads the config in the CLI

`--watch` (`specmint --watch`, `specmint generate --watch`) generates, then generates again when a watched file is saved. The watched files are the config file and, when the spec is a local file, the spec. Core's `watch_targets` lists them and core's `Watcher` (`notify` with `notify-debouncer-full`) watches them, so both CLIs watch the same files the same way. The npm CLI reaches the watcher through the napi addon: the watcher calls back into Node, and Node imports the config again (with a fresh `?reload=` query so the module cache doesn't hand back the old one) and calls `generate`. We chose this over `fs.watch` in Node because a second watcher would need its own debounce and atomic-save handling and would drift from the Rust CLI, and over running the whole loop in Rust because only Node can import a TS or JS config.

kubb v5 watches only the local `input` file with chokidar and a 250 ms debounce. specmint also watches the config, because the issue asks for it and a config edit changes the output as much as a spec edit. The debounce is 200 ms, which folds an editor's burst of events into one run and stays well inside the one second the issue allows. The watcher watches each file's folder, not the file, and keeps only events for the watched names, so an editor that saves by writing a temporary file and renaming it over the spec is still seen, and generated files written next to the spec never start a run.

Every run goes through `generate`, so the run hash decides whether to write: a save that leaves the parsed spec and config unchanged prints the "unchanged, skipped emit" line and writes nothing. `--force` applies to the first run only; forcing every run would defeat that check. A failed run (a broken config, an unreadable spec, a plugin error) prints `error: …` and keeps watching. The watched files are worked out again before every run, so pointing the config at another spec moves the watch to it, and a config that can't be read leaves only the config watched until it is fixed.

The announcement and "changed" lines are built once in core and the napi addon hands them to the npm CLI, so both CLIs print identical text.

## Consequences

- A URL or git spec can't be watched; watch mode says so and watches only the config. A config that can't be loaded at startup leaves the spec unknown, so watch mode says the spec isn't watched until the config loads, then announces it. An inline spec lives in the config, so watching the config covers it.
- specmint reads one spec file for every input (ADR 0015), so there are no files behind relative `$ref`s to watch.
- Files a TS or JS config imports are not watched, and Node keeps their old module after the config is imported again; watch mode says so when it starts, and you restart it after editing one. Each reload also keeps the old config module in memory, which is small enough not to matter for a session.
- The watcher holds a thread and an OS watch per folder for as long as watch mode runs; Ctrl+C closes the watcher and exits with code 0.
- `notify-types` 2.3 needs Rust 1.91, so `Cargo.lock` pins 2.2 for the 1.88 minimum (ADR 0009); the minimum-version job fails if an update moves it, so `.github/dependabot.yml` ignores `notify-types` `>=2.3` until the MSRV moves.
- A watcher error (and a failed hand-off to Node) prints an `error:` line and watching continues; nothing is dropped silently.
