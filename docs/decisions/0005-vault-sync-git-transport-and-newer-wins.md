# ADR-0005: Multi-Machine Vault Sync via Single Git Repo, Newer-Wins, and Device Trust

- **Status**: Accepted
- **Date**: 2026-12-18

## Context

Users run Axrel across multiple Macs and need deterministic, inspectable synchronization of `~/.axrel/vault/` without introducing an Axrel cloud service, user accounts, or a sprawling sync workbench. Raw `git pull`/`git push` alone is unsafe for an AI-accessible vault: merge conflicts leave broken conflict markers in TOML/encrypted files, accidental bulk deletions or plaintext credentials can propagate across machines, and an unverified remote push could inject malicious tool definitions or skills.

### Decision Drivers

- **Zero Axrel cloud, zero accounts**: Users must own their sync transport completely and be able to inspect or recover vault history with standard Git tooling even if Axrel is uninstalled.
- **Never corrupt machine-readable files**: A background sync daemon cannot drop `<<<<<<<` conflict markers into `mcp.toml`, `providers.toml`, or `secrets/*.enc`.
- **Fail-closed trust against remote tampering**: Because `vault/` contains executable surfaces (`mcp.toml`, `http-tools/`, `skills/`), an untrusted or unsigned commit on the remote must never merge silently.

## Decision

Model multi-machine sync as **Git transport + Axrel-owned policy** over a **single private Git repository per `vault_id`** (`crates/axrel-infra/src/sync/`, `crates/axrel-domain/src/sync_*.rs`):

1. **Non-blocking `merge-tree` + deterministic newer-wins**: Sync rounds settle local changes, fetch, run Git `merge-tree`, and apply changes via compare-and-swap (with apply-stash protection) and non-force push (up to 3 retries). When both machines modify a file, Axrel keeps the newer side by author timestamp (tie-broken by `machine_id`, then commit SHA), continues syncing all other files, and writes a synced `.axrel/conflicts/<id>.toml` record for calm review (`keep`, `other`, `edited`, `delete`, `export-other`, plus `--undo`). Encrypted `secrets/*.enc` conflicts allow `keep`/`other` only and never preview raw bytes.
2. **Structured three-way TOML merge**: Non-conflicting entry changes in `vault/mcp.toml`, `vault/providers.toml`, and `vault/skills.toml` are three-way merged using `toml_edit` keyed by entry `name` (`[[server]]`, `[[provider]]`, `[[skill]]`), preserving comments and formatting and validating the merged TOML. Same-key, edit/delete, or invalid-TOML clashes fall back to newer-wins whole-file resolution plus a conflict record.
3. **Pre-commit safety guards**: Staged blobs are scanned for plaintext credential patterns and known secret values before committing (tripped files are unstaged into local holds without logging secret values). Outbound and inbound deletion circuit breakers trip at `>= 20` files or `>= 5` files exceeding `50%` of an area (counting same-blob renames as moves). History rewrites (`remote_rewritten`), newer vault format versions (`remote_too_new`), and mismatched `vault_id` (`vault_id_mismatch`) fail closed.
4. **Ed25519 commit signing & X25519/HPKE device pairing**: Each Mac generates a local `device.seed` (`local/sync/device.seed`, `0600`, never synced) for its Ed25519 SSH signing key (`gpg.format=ssh`, `commit.gpgsign=true`) and uses an X25519 pairing keypair (X25519 private key storage was subsequently hardened into macOS Data Protection Keychain — see [ADR-0011](./0011-keychain-isolated-hpke-pairing-and-transactional-key-rotation.md)). Every sync commit is SSH-signed with `Axrel-Machine`, `Axrel-Round`, and `Axrel-Actor` trailers. Before merging, Axrel verifies every incoming commit against HMAC-sealed `local/sync/trusted.toml`; unsigned or unknown-machine commits halt the round with `unverified_changes`. New Macs pair via a deterministic 6-digit SAS code (`axrel/pair-sas/v2|...`) and Auth-mode HPKE (`X25519HkdfSha256` / `HkdfSha256` / `ChaCha20Poly1305`) sealed into `.axrel/keyshares/<machine>.bin`, gated by Touch ID and deleted after consumption.

## Alternatives Considered

- **Hosted Axrel cloud sync service**: Simplest onboarding UX, but rejected because it violates Principle #1 (Local-First, Always), requires accounts/servers/ongoing ops, and forces users to trust a third-party backend with their agent config topology.
- **File-sync daemons (iCloud Drive / Dropbox / Syncthing)**: Zero Git requirement, but rejected because blind file sync cannot verify Ed25519 commit signatures before touching executable `mcp.toml`/`skills/` files, cannot run pre-commit plaintext secret scanners or deletion circuit breakers, and produces duplicate conflicted copies without structured TOML merges.
- **Blocking Git merge conflicts (standard `git pull` with `<<<<<<<` markers)**: Familiar to Git users, but rejected because conflict markers break TOML parsing and corrupt binary `.enc` files while stalling background sync until manual CLI intervention.

## Consequences

- **Positive**: Zero Axrel cloud dependency; full Git audit history and forward-only restore; no broken conflict markers in vault files; cryptographic device trust and zero-passphrase key transfer between paired Macs (with `.cfk` v2 backups still available out-of-band).
- **Negative / Trade-off**: Requires Git 2.40+ with SSH signing support; non-secret vault files (`mcp.toml`, `skills/`, `knowledge/`, etc.) are stored as plaintext in the user's private Git remote (see [ADR-0007](./0007-sync-e2e-encrypted-remote-deferred.md)).
- **Revisit Trigger**: Revisit transport options only if a non-Git peer-to-peer transport can preserve signed-commit audit history, pre-merge verification, and zero-account local ownership.
