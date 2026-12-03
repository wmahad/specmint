---
name: delete-comment
description: Audit the code comments in a path (or the whole repo), delete them or move them where they belong, and tighten the comment ratchet.
disable-model-invocation: true
---

Run on the path the user names. With no path, run on every source file the ratchet counts (see **Ratchet**).

## 1. Inventory

List every comment in scope with `node scripts/comment-ratchet.mjs --list <path>`. A comment is any `//`, `///`, `//!` or `/* */` in a source file. Text inside string literals is output, not a comment: the banners and headers that plugins write into generated files stay.

Done when every comment in scope is on the list with its `file:line`.

## 2. Categorise

Give each comment exactly one category:

- **Tautology**: says what the code beside it already says. A doc comment that restates the item's name and signature is a tautology.
- **Stale**: describes code, behaviour or plans that are no longer true.
- **Excuse**: explains away a hack, a workaround or a known gap ("for now", "TODO", "best effort", "should be fine"). The comment is what lets the hack spread.
- **Decision record**: states a non-obvious choice and why it was made, which a reader can't get back from the code or the git history.

Read the code around each comment before you decide. A comment is a decision record only if deleting it would lose the *why*; if the code makes the why obvious, it is a tautology.

Done when every comment on the list has one category.

## 3. Act

- **Tautology, Stale**: delete the comment.
- **Excuse**: delete the comment and file an issue for the hack it excused, following `docs/agents/issue-tracker.md`. Name the code by `file:line` and say what a proper fix needs. Label it `needs-triage`.
- **Decision record**: move it into an ADR in `docs/adr/` with the `domain-modeling` skill, then delete the comment. Group decision records about the same choice into one ADR. When the choice already has an ADR, add to it.

Where deleting a comment leaves a name that no longer says what the code does, rename the code. Done when every categorised comment is gone and each excuse has an issue and each decision record has an ADR.

## 4. Ratchet

The ratchet is `scripts/comment-ratchet.mjs`: it counts comments per source file and fails when any file has more than `comment-baseline.json` allows, or when a file not in the baseline has any. CI runs it (`pnpm lint:comments` in the JS (lint) job), so new code is written without comments.

After step 3, run `node scripts/comment-ratchet.mjs --update` to lower the baseline to the new counts. The baseline only ever goes down: `--update` refuses to raise a count.

Done when `node scripts/comment-ratchet.mjs` passes and `comment-baseline.json` matches the counts.

## 5. Ship

Run the repo's checks (`cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `pnpm lint`). Open one PR with the `pr` skill. Its body lists the issues filed and the ADRs written or changed, and gives the comment count before and after.
