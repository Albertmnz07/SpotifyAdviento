## Agent skills

### Issue tracker

Issues and specs live as GitHub Issues in `Albertmnz07/SpotifyAdviento` (managed via `gh` CLI). See `docs/agents/issue-tracker.md`.

### Triage labels

Default canonical triage labels (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`). See `docs/agents/triage-labels.md`.

### Model complexity labels

Implementation issues must be tagged with exactly one model complexity label (`model:low`, `model:medium`, or `model:high`) whenever `/to-tickets` runs or new implementation issues are created. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context layout (`GLOSSARY.md` and `docs/adr/` at the repo root). See `docs/agents/domain.md`.

### Local workflow

Before launching subagents for large specs (scratch caching for offline reviewers) or DB-backed tickets (`#14`–`#19`, `docker info` preflight), see `docs/agents/local-workflow.md`.
