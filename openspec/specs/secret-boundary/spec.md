# Secret Boundary

## Requirements

### Requirement: AEAD secret encryption with domain-separated keys
Secrets (`secret://<name>`) SHALL be stored under `~/.coffer/vault/secrets/*.enc` using `XChaCha20-Poly1305` with 24-byte random nonces and `HKDF-SHA256` domain-separated subkeys (`K_secret_v2`, `K_grant_v2`, `K_seal_v2`). Frame format SHALL be `CF2\x01 || Nonce || Ciphertext+Tag` with AAD `CF2\x01 || u32_be(len(ref)) || ref_bytes`.

### Requirement: Physical privilege split on macOS
On macOS signed builds, only the `Coffer.app` main executable (`--daemon` and GUI) SHALL hold `keychain-access-groups` and `LAContext` Touch ID access. `coffer` CLI, `coffer tool`, `coffer mcp-shim`, and `coffer-proxy` SHALL carry zero Keychain entitlements.

### Requirement: Bidirectional UDS attestation and hardened home
The control plane SHALL split `run/agent.sock`, `run/group.sock`, and `run/admin.sock` inside `0700` `run/`. Signed macOS builds SHALL enforce bidirectional `Coffer.app <-> daemon` `LOCAL_PEERTOKEN` + `SecCodeCheckValidity`, default-deny non-`GET`/`HEAD` `admin.sock` writes from unsigned peers, keep `coffer-cli`/`coffer-proxy` free of `Security.framework`, and resolve home via `getpwuid_r`.

### Requirement: Presence-gated approvals and no kill-switch
Signed builds SHALL never expose a global disable switch for approval checks. On macOS Tier 1, Touch ID approvals (new `secret://` bindings, secret reveal, `destructive` calls, policy downgrades) SHALL originate solely from `Coffer.app`, binding `(call_id, args_sha256, nonce)`; CLI SHALL not expose `approve` or `reject`.

### Requirement: Honest security tiers
Coffer SHALL never silently fall back to an unencrypted `~/.coffer/master.key` file. `coffer status` SHALL report `macos-hardened` for signed Tier-1 builds or `dev-unhardened` for debug builds. Official releases target macOS on Apple Silicon; non-Touch-ID headless sessions SHALL fail closed.

### Requirement: Controlled child injection and stream masking
`coffer run` SHALL resolve secrets over UDS only when every secret holds a sealed scoped TTL `local_process:<argv0>@<cwd>` (or legacy `local_process`) binding, inject into one child (`--secret` > `--env-file` > ambient `secret://`), propagate exit codes/signals, and mask raw/URL/Base64 variants `>= 8` bytes on stdout/stderr and MCP outputs.

### Requirement: Encrypted cross-machine master key backup
Coffer SHALL export/import a single `.cfk` v2 backup using `Argon2id` (bounded params) plus `XChaCha20-Poly1305` bound to the 12-hex master-key fingerprint and a `>= 8` character passphrase, with `0600` writes, overwrite refusal, header-only preview, human-presence gating, audit entries, prior-key preservation, hot key reload and locked-secret reporting.

### Requirement: External R3 out-of-band approval API
`/v1/approvals` SHALL persist requests in `runs.db` V3 with `business_key` idempotency, pending cap 16, expiry, long-poll wait, and `verify` for daemon-signed `PresenceGrant`s checked by HMAC, digest, nonce and single-use consumption. CLI `coffer approval request|status|list|verify` SHALL never expose approve or reject; only daemon holds `K_grant_v2`.
