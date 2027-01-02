---
"specmint": patch
---

`client: { sdk: { mode: "tag" | "flat", name, naming } }` writes the client as classes, as in kubb v5: one class per tag with a root class named by `name`, or one class with every operation. Each instance has its own base URL, headers, auth and transport. reactQuery calls the client functions, so using it together with `sdk` is a config error. Output without `sdk` is unchanged.
