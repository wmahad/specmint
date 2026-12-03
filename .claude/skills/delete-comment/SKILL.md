---
name: delete-comment
description: Audit the code comments in a path (or the whole repo), delete them or move them where they belong, and tighten the comment ratchet.
disable-model-invocation: true
---

Run on the path the user names, or on every file the ratchet counts when they name none.

## 1. Inventory

`node scripts/comment-ratchet.mjs --list [path...]` prints every comment as `file:line: text`. Done when every listed comment is in front of you.

## 2. Categorise

Give each comment exactly one category, after reading the code around it:

- **Tautology**: says what the code beside it already says, including a doc comment that restates its item's name.
- **Stale**: describes code, behaviour or plans that are no longer true.
- **Excuse**: explains away a hack, a workaround or a known gap ("for now", "TODO", "best effort").
- **Decision record**: a non-obvious choice and its reason, which neither the code nor git history gives back.
- **User doc**: text a tool hands to users: clap help (`///` on CLI args), napi JSDoc (`///` on `#[napi]` items), hover docs in a published `.d.ts`, option notes in an example config.

Done when every comment has one category.

## 3. Act

- **Tautology, Stale**: delete.
- **Excuse**: delete, and file an issue for the hack per `docs/agents/issue-tracker.md`, naming the code by `file:line` and what a proper fix needs, labelled `needs-triage`. When an open issue already covers the fix, comment on it instead.
- **Decision record**: move it into an ADR under `docs/adr/` with the `domain-modeling` skill, grouped with records about the same choice, then delete it. In a test, a reason for an expected value moves into that assert's message instead.
- **User doc**: keep it. Clap help can move into `#[arg(help = ...)]`; everything else stays in the baseline until the issue that replaces it lands.

When a name no longer says what its code does once the comment is gone, rename it. Done when every comment is gone except user docs, each excuse has an issue, and each decision record has an ADR or assert message.

## 4. Ratchet

Run `node scripts/comment-ratchet.mjs --update`. Done when `pnpm lint:comments` passes.

## 5. Ship

Run `pnpm test` and `pnpm lint`, then open one PR with the `pr` skill, listing the issues filed, the ADRs written, and the comment count before and after.
