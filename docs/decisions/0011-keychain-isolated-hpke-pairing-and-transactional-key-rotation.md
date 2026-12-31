# ADR-0011: Keychain-Isolated HPKE Pairing and Transactional Master-Key Rotation

- **Status**: Accepted
- **Date**: 2027-01-01

## Context

Multi-machine vault sync ([ADR-0005](./0005-vault-sync-git-transport-and-newer-wins.md)) transfers the 32-byte vault master key from an existing trusted Mac to a newly joined Mac through the private Git repository (`.axrel/keyshares/<machine_id>.bin`) and supports periodic or incident-driven master-key rotation (`rotate-key`). Two subtle security and reliability hazards arise:

1. **Same-UID Git history recovery**: Even though `.axrel/keyshares/<machine_id>.bin` is deleted after consumption, its ciphertext remains permanently in Git commit history. If the recipient's X25519 pairing private key were stored on disk or derived from plaintext `local/sync/device.seed`, any same-UID coding agent could read `device.seed`, derive the X25519 private key, check out the historical keyshare blob from `.git`, and decrypt the raw vault master key with zero Touch ID.
2. **Partial-rotation crash & non-Sync vaults**: Rotating the master key updates multiple stores (Keychain master key, `vault/secrets/*.enc`, HMAC-sealed `tools.sealed.json` / `bindings.sealed.json` / `approvals.sealed.json` / `trusted.mac`, and optionally `vault/.axrel/vault.toml`). A crash mid-rotation — or rotating on a local-only Mac that never configured Sync (no `vault.toml`) — must never corrupt the vault or leave the live daemon holding a stale in-memory key.

## Decision

1. **Separate Ed25519 Git signing identity from Keychain-isolated X25519 pairing private key**:
   - `local/sync/device.seed` (`0600`) derives **only** the Ed25519 OpenSSH commit-signing key (`device_signing_key`) so `git commit -S` and zero-Keychain `skill rollback` work without Keychain access.
   - The 32-byte X25519 pairing private key (`pairing-x25519-v1`) is generated independently and stored exclusively in **macOS Data Protection Keychain** (`crates/axrel-infra/src/pairing_key.rs` / `macos_keychain.rs`, scoped to `<TEAM_ID>.axrel`, `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`), never written to `~/.axrel/local/` in release builds (isolated to `local/pairing.key` in debug/e2e builds only).
2. **End-to-end Touch ID pairing UI in `Axrel.app`**:
   - Pairing uses a deterministic 6-digit SAS code binding `vault_id`, both `machine_id`s, and both device/pairing public keys, plus Auth-mode HPKE (`X25519HkdfSha256` / `HkdfSha256` / `ChaCha20Poly1305`).
   - Both approval (`approve_pair_with_presence`) and keyshare consumption (`consume_pair_with_presence`) are first-class Touch ID commands wired directly into the Sync page (`PairDeviceDialog`) so signed release builds never depend on blocked CLI writes.
   - Approved peer `pairing_pubkey` values are sealed inside HMAC-protected `local/sync/trusted.toml` (`trusted.mac`), and master-key rotation re-seals keyshares exclusively from sealed `trusted.toml` entries.
3. **Two-phase crash-safe rotation and recovery (Sync and non-Sync)**:
   - `reencrypt_secrets` stages all re-encrypted ciphertexts first, writes a dual-MAC sealed `rotation-in-progress.json` marker bound to both `old_key` (pre-commit) and `new_key` (post-commit), commits `new_key` to Keychain while preserving `master-ikm-v2.prev.<old_fp>`, then atomically activates ciphertexts, updates `vault.toml` **only if present** (supporting local-only non-Sync Macs), reseals all local HMAC stores, records `old_fp` in `retired_fingerprints` (blocking keyshare rollback replay), clears the marker, and deletes the backup key.
   - `POST /v1/secrets/recover-rotation` (Touch ID gated in **Settings › Security**) always reloads the actual persisted key from Keychain (never trusting a potentially stale in-memory daemon key), completes idempotent re-sealing and re-encryption, retires `old_fp`, and hot-reloads the daemon and proxy.

## Alternatives Considered

- **Derive X25519 pairing key from `local/sync/device.seed` via HKDF**: Rejected because `device.seed` must remain readable for Git SSH signing (`0600` file), which allows same-UID agents to read `device.seed` and decrypt historical `.axrel/keyshares/*.bin` blobs from `.git` without Touch ID.
- **Passphrase-derived sync key instead of HPKE device pairing**: Rejected because weak user passphrases weaken vault confidentiality and require out-of-band passphrase re-entry on every key rotation; `.cfk` v2 (Argon2id + XChaCha20-Poly1305) remains available as an explicit offline backup mechanism.
- **Interactive CLI pairing (`axrel sync pair --approve` / `--consume`) in release builds**: Rejected because `axrel` CLI is intentionally zero-Keychain and untrusted on `admin.sock` in signed releases ([ADR-0003](./0003-macos-privilege-split-and-proxy-socketpair.md), [ADR-0010](./0010-triple-uds-control-plane-and-bidirectional-peer-attestation.md)); putting pairing inside `Axrel.app` guarantees hardware presence on both Macs.
- **Silent auto-recovery of post-commit rotation on daemon startup without Touch ID**: Rejected because a same-UID attacker replaying an old marker could attempt to reseal tampered local stores; startup cleans only verified pre-commit markers, while post-commit recovery requires explicit Touch ID confirmation.

## Consequences

- **Positive**: Same-UID agents cannot extract the master key from Git keyshare history even with full filesystem and `.git` read access; multi-Mac pairing works end-to-end in signed `Axrel.app`; rotating the master key works identically with or without Sync configured and recovers cleanly from mid-flight crashes.
- **Negative / Trade-off**: Keychain-backed pairing keys are device-bound (`WhenUnlockedThisDeviceOnly`), so wiping Keychain (`uninstall --purge-vault`) or migrating to a new Mac requires pairing or importing a `.cfk` backup.
- **Revisit Trigger**: Revisit if per-session ephemeral X25519 pairing keys or post-quantum hybrid HPKE suites (e.g., X-Wing / ML-KEM-768 + X25519) become standardized in the Rust HPKE ecosystem.
