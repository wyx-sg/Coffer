# ADR-0006: Sync Local-Only Boundaries and `backup/*.sql` Exclusion

- **Status**: Accepted
- **Date**: 2026-12-18

## Context

Users occasionally place machine-specific scratch files, oversized assets (`> 10 MB`), or database dumps (`vault/backup/*.sql`) inside `~/.axrel/vault/`. Syncing SQL dumps through Git bloats repository history and mixes external tool state into Axrel's vault, while forcing users to split `vault/knowledge/` into a separate Git remote would break the single-repository `vault_id` contract and complicate recovery.

## Decision

Keep one Git repository per `vault_id` and provide explicit, safe local-only exclusion boundaries (`crates/axrel-infra/src/sync/state.rs`, `crates/axrel-infra/src/sync/config.rs`):

1. **Exclude `backup/*.sql` by default**: The Axrel-managed `.gitignore` block (`# >>> axrel managed` … `# <<< axrel managed`) always ignores `.DS_Store`, `__pycache__/`, `*.db*`, `*.tmp`, `*.bak`, `.trash/`, and `backup/*.sql`. External tooling owns its SQL dumps outside the synced vault.
2. **Move legacy SQL dumps out during v1 → v2 migration**: `axrel migrate from-v1` copies legacy vault SQL dumps to `<target>/local/backup/` (`0600`), removes the vault copy, and records it in `skipped`.
3. **Surface already-tracked copies honestly**: `/v1/doctor` emits `sync_sql_backups_tracked` as a warning when any `backup/*.sql` file is already tracked in Git so the user can explicitly remove and commit it; Axrel never silently rewrites history or force-pushes deletions.
4. **Per-Mac local-only excludes via `.git/info/exclude`**: `POST /v1/sync/excluded/keep-local` writes untracked paths into an Axrel-managed block (`# >>> axrel local-only` … `# <<< axrel local-only`) inside `.git/info/exclude` and hides them from Sync's `not_synced` list. Already-tracked paths are rejected with `sync_path_tracked` because removing them everywhere requires a deletion-breaker review. Conversely, `POST /v1/sync/excluded/allow-large` adds a path to `.axrel/sync.toml`'s `allow_large` list and clears any local-only exclude.
5. **Single repository per vault**: Splitting `knowledge/` or other vault subdirectories onto separate Git remotes is explicitly out of scope.

## Alternatives Considered

- **Multi-repository sync (splitting `knowledge/` or `skills/` onto separate Git remotes)**: Rejected because multiple remotes break atomic vault snapshots, complicate `vault_id` and machine trust verification, and double conflict/failure states.
- **Silent `git filter-repo` / history rewrite to purge tracked SQL dumps**: Rejected because force-pushing rewritten history violates Axrel's non-force-push safety invariant (`remote_rewritten`) and risks breaking peer Macs.
- **Editing `.gitignore` for per-Mac excludes**: Rejected because `.gitignore` is synced across all Macs; `.git/info/exclude` is natively per-checkout and never propagates.

## Consequences

- **Positive**: Prevents accidental syncing of SQL dumps and oversized local artifacts while preserving a simple single-repo mental model and giving users a clean per-Mac escape hatch.
- **Negative / Trade-off**: Already-tracked files cannot be converted to local-only in one click without first untrack-committing them through normal deletion review.
- **Revisit Trigger**: Only if a compelling multi-team shared-knowledge workflow requires syncing an external read-only Knowledge repository alongside a personal vault (which would require a separate trust and conflict model).
