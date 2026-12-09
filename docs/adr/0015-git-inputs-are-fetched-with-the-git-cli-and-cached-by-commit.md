# Git inputs are fetched with the git CLI and cached by commit

A `git+<repo>#<ref>:<path>` input is read by running `git`, as kubb v5 does: a shallow (`--depth 1`), blob-less (`--filter=blob:none`) fetch of the one ref into a scratch folder under `cache.dir`, then `git cat-file blob FETCH_HEAD:<path>`, so only the commit, its trees and the one spec file are downloaded. We chose this over fetching raw files over HTTPS from known hosts because it works for any host and any protocol git speaks, and a private repository uses the user's own credential helper or SSH key, so specmint never handles a git credential. `GIT_TERMINAL_PROMPT=0` makes git fail instead of waiting for a password, and every message prints the repository without its user and password.

kubb fetches into a temporary folder on every run. specmint caches the spec file under `cache.dir/git/<sha256 of repo, ref and path>/` with the commit it came from, in the same place and format as the URL cache, so the next run asks `git ls-remote` which commit the ref points at and reuses the file when it is the same, the way an HTTP ETag check does. A ref that is a full commit SHA can't move, so its cached file is reused without contacting the remote, and a pinned run works offline.

## Consequences

- A git input needs `git` on the `PATH`; without it the run fails and says so.
- `cache.useContentHash: false` fetches every run, `cache.useEtag: false` reuses the cached file without the `ls-remote` check, and `--force` always fetches, as for URL inputs.
- A relative `$ref` to another file in the repository is not resolved, because specmint reads one spec file for every input.
