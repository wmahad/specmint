# Contributing to specmint

Thanks for helping. Bug reports, fixes and new kubb features are all welcome.

## Before you start

- For bugs and planned work, use [Issues](https://github.com/wmahad/specmint/issues). Issues labelled `ready-for-agent` or `ready-for-human` are ready to pick up.
- For questions and ideas, use [Discussions](https://github.com/wmahad/specmint/discussions).
- For anything bigger than a small fix, comment on the issue first so we can agree on the approach.

`GLOSSARY.md` defines the project's terms, and `docs/adr/` records decisions that are already made. Please use the glossary's words in code, issues and docs.

## Setup

You need Rust (stable, via [rustup](https://rustup.rs)) and Node 22.18 or newer with [pnpm](https://pnpm.io).

```bash
pnpm install   # install workspace dependencies
pnpm test      # run every crate's tests
pnpm lint      # clippy for the Rust code, oxlint for the npm package
pnpm format    # format the Rust code
pnpm build     # build the Node addon for your platform
```

These run through Turborepo, which caches results, so a repeat run only redoes what changed.

The Rust CLI takes the same flags as `specmint` and reads only `specmint.config.json`:

```bash
cargo run -p specmint-cli -- generate --force --timings
cargo run -p specmint-cli -- validate ./openapi.yaml
```

## Repository layout

```
crates/
├── specmint-core/      # pipeline: config → source → adapter → naming → plugins → write
├── specmint-plugin-*/  # one crate per plugin
├── specmint-hooks/     # shared by the hook plugins (ADR 0023)
├── specmint-plugins/   # the built-in plugins in one list
├── specmint-cli/       # Rust CLI, for development and benchmarks
└── specmint-napi/      # Node addon
packages/specmint/      # the npm package: bin, config helper, addon loader
docs/                   # user docs, plus adr/ and agents/
```

Core never depends on a plugin. All plugins are compiled into one addon and switched on in config (ADR 0001). The npm package gets its binary from a `@specmint/<platform>` package (ADR 0021).

## Pull requests

- Keep each PR to one change, and link the issue it closes.
- Add or update tests for the change.
- Document a new option in `docs/`: a row in its table and, if needed, a short example.
- If the generated output changes, say so in the PR and explain why.
- If the change reaches `specmint` users, run `pnpm changeset` and commit the changeset it writes. Merging the Version Packages PR that the release workflow keeps open bumps the version, writes `packages/specmint/CHANGELOG.md` and publishes.
- CI must pass, and a maintainer reviews every PR before it is merged. PRs are squash-merged, so the PR title becomes the commit message: write it as a short summary of the change.

By contributing, you agree that your work is licensed under the [MIT License](LICENSE), and you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).
