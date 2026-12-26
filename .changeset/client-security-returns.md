---
"specmint": minor
---

The client sends each operation's `security`: `client.setConfig({ auth })` or a call's `auth` takes a token or a callback per scheme, placed as an API key in a header, query or cookie, or as a basic, bearer or other `Authorization` credential, and `security: []` sends none. An operation's or path's `servers` win over the configured base URL. `throwOnErrorDefault` sets whether calls throw by default, with types following, and `returnType` picks `full`, `data` (the body) or `plain` (the result without `.unwrap()`). A `mutualTLS` security scheme no longer fails the run.
