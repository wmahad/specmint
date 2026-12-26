---
"specmint": minor
---

The client sends each operation's `security`: `client.setConfig({ auth })` or a call's `auth` takes a token or a callback per scheme, placed as an API key in a header, query or cookie, or as a basic, bearer or other `Authorization` credential, and `security: []` sends none. An operation's or path's `servers` win over the configured base URL, and a call's `baseURL`, sent as given, wins over both. Result `headers` suggest the header names the status declares. A security requirement naming an undeclared scheme is now a spec problem, extra `servers` entries are a note, and a run warns when two schemes of one requirement share a header, query parameter or cookie. `throwOnErrorDefault` sets whether calls throw by default, with types following, and `returnType` picks `full`, `data` (the body) or `plain` (the result without `.unwrap()`). A `mutualTLS` security scheme no longer fails the run.
