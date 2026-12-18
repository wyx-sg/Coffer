# Sync Local-Only Boundaries and `backup/work.sql`

- Date: 2026-12-18
- Status: implemented (P0/P3 local-only path); single Git repository per vault is the settled contract (`knowledge/` remote split is not planned).

## Decision

1. **`vault/backup/work.sql` is excluded by default.** The Coffer-managed `.gitignore` block in
   `crates/coffer-infra/src/sync/state.rs` includes `backup/work.sql`; `work` owns SQL dump backups
   outside the synced vault (for example `~/.local/state/work/backup/work.sql`).
2. **v1 → v2 migration moves the file out of the vault.** `coffer migrate from-v1` copies
   `vault/backup/work.sql` to `<target>/local/backup/work.sql` with mode `0600`, removes the vault
   copy, and records `vault/backup/work.sql` in `skipped`.
3. **Existing vaults surface tracked copies honestly.** `/v1/doctor` reports
   `sync_work_sql_tracked` as a warning when `backup/work.sql` is still tracked in Git so the user can
   move it out and commit the removal; Coffer never silently force-pushes a deletion.
4. **Local-only paths use `.git/info/exclude` (P3).** `POST /v1/sync/excluded/keep-local` adds an
   untracked file to the Coffer-managed block in `.git/info/exclude` and hides it from Sync's
   `not_synced` list. Tracked files are refused with `sync_path_tracked` because removing them
   everywhere needs a deletion-breaker review. `POST /v1/sync/excluded/allow-large` writes
   `allow_large` to `.coffer/sync.toml` and removes local-only excludes before a follow-up round.
5. **No implicit remote or encryption boundary change.** The vault continues to sync as one Git
   repository per `vault_id`; splitting `knowledge/` onto a separate remote is not planned. An
   end-to-end encrypted remote is also deferred/not planned for now; `local-only` remains the safe
   per-path escape hatch.
