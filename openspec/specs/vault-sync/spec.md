# Vault Sync

## Requirements

### Requirement: Round engine with explicit guards and history
`axrel sync now` SHALL run a locked round: settle local changes into an SSH-signed commit with `Axrel-Machine`/`Axrel-Round`/`Axrel-Actor` trailers, scan staged blobs, hold tripped deletions, fetch, refuse rewritten history or mismatched `vault_id`/newer format, verify signatures, merge via `merge-tree`, CAS-apply, push without force (3 retries), and log rounds in `runs.db`.

### Requirement: Non-blocking newer-wins conflicts and resolution
When both machines change a file, Axrel SHALL keep the newer side by author time (`machine_id`/commit tiebreak), continue syncing other files, and write a synced `.axrel/conflicts/<id>.toml` record. Detail previews text only (never binary or `.enc` bytes); resolution supports `keep`, `other`, `edited`, `delete`, `export-other`, and `--undo`; secrets allow only `keep`/`other`.

### Requirement: Structured TOML config merge
Sync SHALL three-way merge non-conflicting entry edits in `vault/mcp.toml`, `providers.toml`, and `skills.toml` with `toml_edit` keyed by entry name (`[[server]]`/`[[provider]]`/`[[skill]]`) and validate merged TOML. Same-key, edit/delete, or invalid-TOML clashes SHALL fall back to newer-wins whole-file resolution with a conflict record.

### Requirement: Plaintext secret holds
Pre-commit scans SHALL check staged blobs for plaintext secret patterns and known secret values. Hits SHALL be unstaged into local holds whose reports omit secret values, supporting `allow` (blob-hash whitelist), TOML `move-to-secret`, and open-editor actions without agent-prompt leakage.

### Requirement: Outbound and inbound deletion circuit breakers
Deletion breakers SHALL trip at `>= 20` files or `>= 5` files exceeding `50%` of a vault area, counting same-blob renames as moves. Outbound holds allow `restore` or `apply`; inbound holds pause the round and allow `apply` deletions or `keep-local` upload.

### Requirement: Ed25519 commit signing and trusted-machine verification
Each Mac SHALL generate `local/sync/device.seed` (`0600`) deriving an Ed25519 SSH signing key (`gpg.format=ssh`, `commit.gpgsign=true`) and publish its public key in `.axrel/machines/<id>.toml`. Before merging, Axrel SHALL verify incoming commits against `local/sync/trusted.toml`, halting with `unverified_changes` on unsigned, tampered, or unknown-machine commits.

### Requirement: X25519/HPKE device pairing with 6-digit SAS
New Macs SHALL pair via `.axrel/keyshares/<machine>.request.json` and a 6-digit SAS code binding `vault_id`, machine IDs, and keys. The X25519 pairing secret SHALL live in Keychain (`pairing-x25519-v1`), never derived from `device.seed`. Both approval and consumption SHALL gate on Touch ID in `Axrel.app`, sealing via Auth-mode HPKE and deleting keyshares afterward.

### Requirement: Vault master-key rotation
Key rotation SHALL gate on Touch ID, generate a 32-byte key, re-encrypt `vault/secrets/*.enc`, update `vault.toml` if present, reseal local stores, retire the old fingerprint, clear stale keyshares, and push if Sync is configured. Interrupted recovery SHALL reload the persisted Keychain key and hot-reload the daemon.

### Requirement: Join, backups, local-only excludes, and machine descriptors
Join SHALL require an Axrel vault remote (rejecting v1 `manifest.json` repos or mismatched `vault_id`), preview diffs and `> 10 MB` skips, save a local backup, and create a join commit. Untracked paths MAY stay local via `.git/info/exclude` (tracked paths return `sync_path_tracked`); `backup/*.sql` dumps are ignored by default. Machines support rename-self and forget-other.

### Requirement: Sync scheduling, remotes, CLI parity, and doctor
Auto sync SHALL default on (30s debounce + 10m fetch), pausable with backoff; remotes SHALL reject credential URLs and sanitize output. CLI SHALL expose `axrel sync status|now|pause|resume|history|show|conflicts|resolve|holds|hold|restore|machines|machine|remote|join|scan|pair|rotate-key` (`--json`; signed Tier-1 writes require `Axrel.app`), and `/v1/doctor` SHALL surface sync issues.
