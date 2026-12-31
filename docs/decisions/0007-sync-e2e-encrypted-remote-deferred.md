# ADR-0007: End-to-End Encrypted Sync Remote Deferred

- **Status**: Deferred (not planned for `v1.0.0`; revisit only if a zero-trust remote host requirement emerges)
- **Date**: 2026-12-18

## Context

Under Axrel's current sync design ([ADR-0005](./0005-vault-sync-git-transport-and-newer-wins.md)), `vault/secrets/*.enc` are always `CF2\x01` `XChaCha20-Poly1305` ciphertext, commits are Ed25519 SSH-signed and verified against `local/sync/trusted.toml`, and pairing keyshares are HPKE-encrypted. However, non-secret files (`knowledge/`, `skills/`, `http-tools/`, `mcp.toml`, `providers.toml`) remain plaintext in the user's private Git repository. Fully encrypting the Git remote (for example via `git-remote-gcrypt`) adds external binary dependencies, extra key-custody failure modes, and breaks server-side Git inspection and recovery workflows.

## Decision

Defer end-to-end encrypted Git remotes beyond `v1.0.0`. The supported sync boundary remains a private Git repository combined with:

- `CF2\x01` encrypted `secrets/*.enc` files (master key never synced in plaintext).
- Ed25519 SSH-signed commits verified against local `trusted.toml` (`unverified_changes` fail-closed guard).
- Pre-commit plaintext secret scanning, deletion circuit breakers, and rollback/format/`vault_id` guards.
- Per-path local-only excludes (`.git/info/exclude` and `.axrel/sync.toml`, per [ADR-0006](./0006-sync-local-only-boundaries.md)) for files that must never leave a Mac.

If a zero-trust remote host requirement is prioritized later, the reserved phased design is an **opt-in external transport helper** (such as `git-remote-gcrypt` via `gcrypt::` URLs when installed on `PATH`) that keeps all Axrel policy checks ahead of the transport, refuses silent fallback to plaintext Git, introduces no custom cryptography, and requires no forced history rewrite. Per-area remote splits (such as isolating `knowledge/` to a separate remote) remain permanently out of scope.

## Alternatives Considered

- **Bundle `git-remote-gcrypt` as a mandatory v1.0.0 sync dependency**: Rejected because requiring external GPG/gcrypt binaries complicates installation, breaks standard GitHub/GitLab diff inspection, and adds recovery failure modes when users already control private repos and encrypt secrets with `CF2\x01`.
- **Custom object-level encryption layer on top of Git**: Rejected to avoid inventing bespoke Git encryption formats when `secrets/*.enc` already protects all credentials with standard `XChaCha20-Poly1305`.

## Consequences

- **Positive**: Keeps `v1.0.0` sync simple, auditable with standard Git tools, and free of fragile external helper dependencies or extra recovery passphrases.
- **Negative / Trade-off**: Users must trust their private Git host (or self-hosted Git server) with non-secret vault files (`knowledge/`, `skills/`, tool/provider definitions) and keep strictly local-only documents out of sync via `.git/info/exclude`.
- **Revisit Trigger**: Open an implementation ADR if enterprise or high-sensitivity users require zero-knowledge remote Git hosting for `knowledge/` and `http-tools/` (following the reserved opt-in `gcrypt::` external-helper path with zero silent plaintext fallback).
