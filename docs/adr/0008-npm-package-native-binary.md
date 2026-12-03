# The npm package downloads one native binary per platform

The `specmint` npm package carries no binary. A postinstall script downloads the addon for the current platform from GitHub Releases through the GitHub API, because browser download URLs return 404 for private repositories even with a token. The postinstall script and the CLI's binding loader share one list of supported platforms, so they always agree on which binary to look for. #8 replaces this with per-platform npm packages.
