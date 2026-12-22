# ADR-0005: Multi-Machine Vault Sync via Single Git Repo, Newer-Wins, and Device Trust

- **Status**: Accepted
- **Date**: 2026-12-18

## Context

Users run Coffer across multiple Macs and need deterministic, inspectable synchronization of `~/.coffer/vault/` without introducing a Coffer cloud service, user accounts, or a sprawling sync workbench. Raw `git pull`/`git push` alone is unsafe for an AI-accessible vault: merge conflicts leave broken conflict markers in TOML/encrypted files, accidental bulk deletions or plaintext credentials can propagate across machines, and an unverified remote push could inject malicious tool definitions or skills.

## Decision

Model multi-machine sync as **Git transport + Coffer-owned policy** over a **single private Git repository per `vault_id`** (`crates/coffer-infra/src/sync/`, `crates/coffer-domain/src/sync_*.rs`):

1. **Non-blocking `merge-tree` + deterministic newer-wins**: Sync rounds settle local changes, fetch, run Git `merge-tree`, and apply changes via compare-and-swap (with apply-stash protection) and non-force push (up to 3 retries). When both machines modify a file, Coffer keeps the newer side by author timestamp (tie-broken by `machine_id`, then commit SHA), continues syncing all other files, and writes a synced `.coffer/conflicts/<id>.toml` record for calm review (`keep`, `other`, `edited`, `delete`, `export-other`, plus `--undo`). Encrypted `secrets/*.enc` conflicts allow `keep`/`other` only and never preview raw bytes.
2. **Structured three-way TOML merge**: Non-conflicting entry changes in `vault/mcp.toml`, `vault/providers.toml`, and `vault/skills.toml` are three-way merged using `toml_edit` keyed by entry `name` (`[[server]]`, `[[provider]]`, `[[skill]]`), preserving comments and formatting and validating the merged TOML. Same-key, edit/delete, or invalid-TOML clashes fall back to newer-wins whole-file resolution plus a conflict record.
3. **Pre-commit safety guards**: Staged blobs are scanned for plaintext credential patterns and known secret values before committing (tripped files are unstaged into local holds without logging secret values). Outbound and inbound deletion circuit breakers trip at `>= 20` files or `>= 5` files exceeding `50%` of an area (counting same-blob renames as moves). History rewrites (`remote_rewritten`), newer vault format versions (`remote_too_new`), and mismatched `vault_id` (`vault_id_mismatch`) fail closed.
4. **Ed25519 commit signing & X25519/HPKE device pairing**: Each Mac generates a local `device.seed` (`local/sync/device.seed`, `0600`, never synced) and derives independent Ed25519 SSH signing and X25519 pairing keys via HKDF-SHA256. Every sync commit is SSH-signed (`gpg.format=ssh`, `commit.gpgsign=true`) with `Coffer-Machine`, `Coffer-Round`, and `Coffer-Actor` trailers. Before merging, Coffer verifies every incoming commit against `local/sync/trusted.toml`; unsigned or unknown-machine commits halt the round with `unverified_changes`. New Macs pair via a deterministic 6-digit SAS code (`coffer/pair-sas/v2|...`) and Auth-mode HPKE (`X25519HkdfSha256` / `HkdfSha256` / `ChaCha20Poly1305`) sealed into `.coffer/keyshares/<machine>.bin`, gated by Touch ID on the approving Mac and deleted after consumption.

## Consequences

- **Positive**: Zero Coffer cloud dependency; full Git audit history and forward-only restore; no broken conflict markers in vault files; cryptographic device trust and zero-passphrase key transfer between paired Macs (with `.cfk` v2 backups still available out-of-band).
- **Negative / Trade-off**: Requires Git 2.40+ with SSH signing support; non-secret vault files (`mcp.toml`, `skills/`, `knowledge/`, etc.) are stored as plaintext in the user's private Git remote (see [ADR-0007](./0007-sync-e2e-encrypted-remote-deferred.md)).
