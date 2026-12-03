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
- **Tool text**: text a tool reads from a comment, such as clap help (`///` on CLI args).

Done when every comment has one category.

## 3. Act

- **Tautology, Stale**: delete.
- **Excuse**: delete, and file an issue for the hack per `docs/agents/issue-tracker.md`, naming the code by `file:line` and what a proper fix needs, labelled `needs-triage`. When an open issue already covers the fix, comment on it instead.
- **Decision record**: move it into an ADR under `docs/adr/` with the `domain-modeling` skill, grouped with records about the same choice, then delete it. In a test, a reason for an expected value moves into that assert's message instead.
- **Tool text**: move it into the tool's own attribute (`#[arg(help = ...)]`), then delete the comment.

When a name no longer says what its code does once the comment is gone, rename it. Doc comments that users see (napi JSDoc, hover docs on config types, notes in an example config) are comments too: what they say belongs in the README. Done when no comment is left, each excuse has an issue, and each decision record has an ADR or assert message.

## 4. Ratchet

Run `node scripts/comment-ratchet.mjs --update`. Done when `pnpm lint:comments` passes.

## 5. Ship

Run `pnpm test` and `pnpm lint`, then open one PR with the `pr` skill, listing the issues filed, the ADRs written, and the comment count before and after.
