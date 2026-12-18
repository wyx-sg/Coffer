# Vault Sync

## Requirements

### Requirement: Round engine with explicit guards and history
`coffer sync now` SHALL run a locked round: settle local changes into a commit with `Coffer-Machine`/`Coffer-Round`/`Coffer-Actor` trailers, scan staged blobs for plaintext/known secrets pre-commit, hold tripped deletions, fetch, refuse rewritten history and newer format/mismatched `vault_id`, merge via `merge-tree`, CAS-apply to the worktree, push without force (3 retries), and persist status.

### Requirement: Non-blocking newer-wins conflicts and resolution
When both machines change a file, Coffer SHALL keep the newer side by author time (machine-id/commit tiebreak), keep syncing other files, and write a synced `.coffer/conflicts/<id>.toml` record. Detail SHALL show text previews only (never binary/encrypted bytes); resolution SHALL support keep, other, edited, delete-everywhere and export-other; secrets allow only keep/other.

### Requirement: Plaintext and deletion breaker holds
Plaintext hits SHALL be unstaged into holds whose reports omit values, supporting allow (blob-hash whitelist), TOML move-to-secret and open-editor, without agent-prompt actions. Breakers SHALL trip at 20 files or 5 files over 50% of an area, counting same-blob moves as moves; outbound holds allow restore/apply, inbound holds pause the round and allow apply-deletions or keep-local upload.

### Requirement: Join, backups and machine descriptors
Join SHALL require a Coffer vault remote (rejecting v1 `manifest.json` repos or different `vault_id`), preview download/upload/differ and skipped large files, save a local backup, and create a join commit; start requires an empty repo or same vault. Each machine SHALL own a random descriptor (platform, version, key fingerprint, last sync) with rename-self and truthful forget-other.

### Requirement: Sync scheduling, remotes, CLI and doctor
Auto sync SHALL default on after setup (30s debounce + 10m fetch), pausable with backoff; remotes SHALL reject credential URLs and sanitize output; files over 10 MB SHALL be skipped and listed. CLI SHALL offer `coffer sync status|now|pause|resume|history|show|conflicts|resolve|holds|hold|restore|machines|machine|remote|join|scan` (JSON); `/v1/doctor` SHALL expose sync issues to UI/Menu Bar.

### Requirement: Structured TOML config merge
Sync SHALL three-way merge non-conflicting changes in `vault/mcp.toml`, `providers.toml` and `skills.toml` with `toml_edit` keyed by entry name (`[[server]]`/`[[provider]]`/`[[skill]]`) and validate merged TOML; same-key, edit/delete or invalid-input clashes SHALL fall back to newer-wins whole-file with a conflict record.
