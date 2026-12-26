# Platform packages carry the native binary

The `specmint` npm package carries no binary. Each supported platform gets a platform package, `specmint-<platform>`, that holds only that platform's addon, and `specmint` lists all of them as exact-version optional dependencies, so npm installs the one whose `os`, `cpu` and `libc` match. This is napi-rs's own layout. It replaces a postinstall script that downloaded the addon from GitHub Releases: there is no install script, nothing is fetched outside npm, and an install works offline from a populated npm cache.

## Consequences

- `src/platform.mts` is the one list of supported platforms. The CLI's loader picks the platform from it and requires `<napi.packageName>-<platform>`, or the `specmint.<platform>.node` that `pnpm build` leaves in a source checkout. `napi.targets` in `package.json` and both matrices in `.github/workflows/release.yml` are checked against it by `test/release.test.mts`.
- `napi.packageName` names the platform packages. Moving them under an npm scope changes only that setting.
- Releases go through Changesets. Each PR adds a changeset; the release workflow keeps a Version Packages PR open while changesets are pending, and once it is merged builds every platform, installs the packed packages on each platform, then publishes the platform packages before `specmint` with npm provenance. It tags `specmint@<version>` and creates its GitHub release, and a later run creates either one that is missing for a version already on npm, on the commit its provenance names. A run publishes only when no changesets are pending, the version is not on npm yet and the `NPM_TOKEN` secret is set, and a manual run retries a release without a code change.
- Linux binaries are cross-built as napi-rs's package template builds them: x64 gnu with napi-rs's cross toolchain against glibc 2.17, and musl with cargo-zigbuild. arm64 gnu also uses cargo-zigbuild against glibc 2.17, because the cross toolchain's gcc cannot build ring's arm64 assembly.
- Installing with `--no-optional` or `--omit=optional` leaves specmint without a binary, and the CLI says so.
