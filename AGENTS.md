# specmint

## Agent skills

### Issue tracker

Issues are tracked in GitHub Issues on `wmahad/specmint`, using the `gh` CLI. See `docs/agents/issue-tracker.md`.

### Triage labels

The five default triage labels: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `GLOSSARY.md` and `docs/adr/` at the repo root, created as needed. See `docs/agents/domain.md`.

## User docs

Options are documented in `docs/`, not in `README.md`: one table row, plus a short example when the row isn't enough. Edge cases belong in the run's warnings or an ADR. `README.md` stays around 80 lines.
