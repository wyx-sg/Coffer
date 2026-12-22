# ADR-0006: Sync Local-Only Boundaries and `backup/work.sql` Exclusion

- **Status**: Accepted
- **Date**: 2026-12-18

## Context

Users occasionally place machine-specific scratch files, oversized assets (`> 10 MB`), or legacy database dumps (`vault/backup/work.sql`) inside `~/.coffer/vault/`. Syncing SQL dumps through Git bloats repository history and mixes external tool state into Coffer's vault, while forcing users to split `vault/knowledge/` into a separate Git remote would break the single-repository `vault_id` contract and complicate recovery.

## Decision

Keep one Git repository per `vault_id` and provide explicit, safe local-only exclusion boundaries (`crates/coffer-infra/src/sync/state.rs`, `crates/coffer-infra/src/sync/config.rs`):

1. **Exclude `backup/work.sql` by default**: The Coffer-managed `.gitignore` block (`# >>> coffer managed` … `# <<< coffer managed`) always ignores `.DS_Store`, `__pycache__/`, `*.db*`, `*.tmp`, `*.bak`, `.trash/`, and `backup/work.sql`. External task tooling owns its SQL dumps outside the synced vault.
2. **Move `backup/work.sql` out during v1 → v2 migration**: `coffer migrate from-v1` copies `vault/backup/work.sql` to `<target>/local/backup/work.sql` (`0600`), removes the vault copy, and records it in `skipped`.
3. **Surface already-tracked copies honestly**: `/v1/doctor` emits `sync_work_sql_tracked` as a warning when `backup/work.sql` is already tracked in Git so the user can explicitly remove and commit it; Coffer never silently rewrites history or force-pushes deletions.
4. **Per-Mac local-only excludes via `.git/info/exclude`**: `POST /v1/sync/excluded/keep-local` writes untracked paths into a Coffer-managed block (`# >>> coffer local-only` … `# <<< coffer local-only`) inside `.git/info/exclude` and hides them from Sync's `not_synced` list. Already-tracked paths are rejected with `sync_path_tracked` because removing them everywhere requires a deletion-breaker review. Conversely, `POST /v1/sync/excluded/allow-large` adds a path to `.coffer/sync.toml`'s `allow_large` list and clears any local-only exclude.
5. **Single repository per vault**: Splitting `knowledge/` or other vault subdirectories onto separate Git remotes is explicitly out of scope.

## Consequences

- **Positive**: Prevents accidental syncing of `work.sql` dumps and oversized local artifacts while preserving a simple single-repo mental model and giving users a clean per-Mac escape hatch.
- **Negative / Trade-off**: Already-tracked files cannot be converted to local-only in one click without first untrack-committing them through normal deletion review.
