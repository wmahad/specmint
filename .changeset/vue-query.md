---
"specmint": patch
---

Add the `vueQuery` plugin, kubb v5's `plugin-vue-query`: key helpers, query and mutation factories and, with `hooks: true`, `useX` hooks for `@tanstack/vue-query` v5, written to `vue-hooks/`. Parameters can be refs or getters, and a query refetches when they change. It takes reactQuery's options except `suspense`. Output of the other plugins is unchanged.
