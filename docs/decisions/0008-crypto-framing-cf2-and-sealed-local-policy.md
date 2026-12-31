# ADR-0008: `CF2\x01` AEAD Secret Framing and HMAC-Sealed Local Policy

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

In a local-first workstation model where prompt-injected coding agents share the user's UID and filesystem permissions, encrypting secrets alone is insufficient:

1. Without binding each ciphertext to its `secret://<name>` reference in AAD, an attacker could copy `vault/secrets/prod-token.enc` over `vault/secrets/test-token.enc` (a cross-reference swap attack) to route a production secret to a test endpoint.
2. Without cryptographic integrity on local policy and destination binding files (`~/.axrel/local/policy/`), a same-UID agent could edit a tool's risk level from `destructive` to `read` or add an attacker-controlled URL to a secret's allowed destinations.
3. Reusing a single raw master key directly across secret encryption, policy MACs, and approval grant tokens risks cross-protocol key misuse.

### Decision Drivers

- **Multi-Mac offline nonce safety**: Multiple Macs encrypt secrets independently under the same root key without a central nonce counter; the AEAD cipher must tolerate random nonces safely at scale.
- **Same-UID tamper evidence**: Every local security policy file (`tools`, `bindings`, `approvals`, `trusted.toml`) must fail closed if modified by a same-UID agent.
- **Zero legacy crypto drag**: Cleanly separate `v1.0.0` runtime crypto from legacy `v0.x` Fernet (handled strictly offline in `axrel migrate from-v1`).

## Decision

Implement pure, domain-separated cryptography in `crates/axrel-domain/src/crypto.rs`, `approval.rs`, `policy.rs`, and `key_backup.rs`:

1. **HKDF-SHA256 subkey hierarchy**: Derive three independent 32-byte subkeys from the 32-byte root master key (`KeySet::derive`) with distinct info strings:
   - `K_secret_v2` (`"axrel/secret-aead/v2"`) — AEAD encryption of `vault/secrets/*.enc`.
   - `K_grant_v2` (`"axrel/presence-grant/v2"`) — HMAC-SHA256 signing of single-use `PresenceGrant` approval tokens.
   - `K_seal_v2` (`"axrel/boundary-seal/v2"`) — purpose-bound HMAC-SHA256 seals for local policy and binding files.
2. **`CF2\x01` AEAD secret frame**: Encrypt each secret with `XChaCha20-Poly1305` and a fresh 24-byte random nonce into `CF2\x01 || Nonce(24B) || Ciphertext+Tag(16B)` with AAD `"CF2\x01" || u32_be(len(name)) || name_bytes`.
3. **HMAC-sealed local policy & bindings (fail-closed)**:
   - `~/.axrel/local/policy/tools.sealed.json` (purpose `"axrel-policy-seal/v1"`) stores per-tool overrides, anti-rug-pull `observed_risk` baselines, `disabled_tools`, and `tool_reach`. Any tampering fails closed to `RiskLevel::Destructive` (`PolicyStoreError::Tampered`).
   - `~/.axrel/local/policy/bindings.sealed.json` (purpose `"axrel-secret-bindings-seal/v1"`) stores canonical secret destination bindings (`provider:<name>@origin`, `mcp:<name>:stdio:<sha256_16B>`, `mcp:<name>:http:<canonical_url>`, `http:<group>:<env>@origin`, `channel:<kind>:<uid>@origin[:bridge:<sha256_16B>]`, `local_process:<argv0>@<cwd>`). Any tampering fails closed to zero granted bindings.
   - `~/.axrel/local/policy/approvals.sealed.json` seals pending approval rows and consumed single-use `PresenceGrant` IDs, and `~/.axrel/local/sync/trusted.mac` seals `local/sync/trusted.toml` under `K_seal_v2`, failing closed on tampering or deletion.
4. **Master key custody & `.cfk` v2 backup**: On signed macOS builds, the root master key lives in Keychain (`dev.axrel.v2.master-key`, or `dev.axrel.v2-dev.master-key` in debug builds) with zero silent fallback to a plaintext `master.key` file. Cross-machine offline backups use `.cfk` v2 JSON envelopes (`Argon2id` default `m=65536 KiB, t=3, p=1`, import minimum `m >= 19 MiB, t >= 2, p >= 1` + `XChaCha20-Poly1305` with full-header AAD binding format, KDF parameters, salt, nonce, and fingerprint).

## Alternatives Considered

- **Keep `v0.x` Fernet (AES-128-CBC + HMAC-SHA256) without ref-bound AAD**: Avoids migration, but rejected because Fernet lacks AAD (enabling cross-file ciphertext swapping between `prod` and `test` secret refs) and uses 128-bit CBC instead of modern 256-bit AEAD.
- **AES-256-GCM instead of `XChaCha20-Poly1305`**: Hardware-accelerated on Apple Silicon, but rejected because AES-GCM's 96-bit nonce collapses catastrophically on random-nonce collision across many offline re-encryptions/rotations, whereas `XChaCha20-Poly1305`'s 192-bit nonce makes random-nonce reuse cryptographically negligible while staying fast in pure Rust (`#![forbid(unsafe_code)]`).
- **Store policy inside SQLite without HMAC seals**: Simpler CRUD, but rejected because same-UID prompt-injected agents can open and mutate `runs.db` directly; fail-closed HMAC sealing under `K_seal_v2` makes unauthorized policy edits immediately detectable and forces escalation to `RiskLevel::Destructive` / zero bindings.

## Consequences

- **Positive**: Cross-ref ciphertext swapping is cryptographically rejected; same-UID tampering with local policy or destination bindings cannot weaken approvals or redirect secrets; legacy `v0.x` Fernet crypto is migrated offline via `axrel migrate from-v1` instead of complicating runtime crypto.
- **Negative / Trade-off**: Rotating or importing a replacement master key requires atomically resealing all HMAC-sealed local stores (`tools`, `bindings`, `approvals`, `trusted.mac`), handled transactionally per [ADR-0011](./0011-keychain-isolated-hpke-pairing-and-transactional-key-rotation.md).
- **Revisit Trigger**: Open a `CF2\x02` versioning ADR if post-quantum hybrid KDF/KEM or per-secret envelope key wrapping becomes required.
