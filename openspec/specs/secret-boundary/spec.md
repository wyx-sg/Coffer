# Secret Boundary

## Requirements

### Requirement: AEAD secret encryption with domain-separated keys
Secrets (`secret://<name>`) SHALL be stored under `~/.coffer/vault/secrets/*.enc` using `XChaCha20-Poly1305` with 24-byte random nonces and `HKDF-SHA256` domain-separated subkeys (`K_secret_v2`, `K_grant_v2`, `K_seal_v2`). Frame format SHALL be `CF2\x01 || Nonce || Ciphertext+Tag` with AAD `CF2\x01 || u32_be(len(ref)) || ref_bytes`.

### Requirement: Physical privilege split on macOS
On macOS signed builds, only the `Coffer.app` main executable (`--daemon` and GUI) SHALL hold `keychain-access-groups` and `LAContext` Touch ID access. `coffer` CLI, `coffer tool`, `coffer mcp-shim`, and `coffer-proxy` SHALL carry zero Keychain entitlements.

### Requirement: Bidirectional UDS attestation and hardened home
The control plane SHALL listen on `~/.coffer/run/daemon.sock` inside a `0700` directory. On macOS signed builds, zero-privilege clients SHALL verify the daemon via `LOCAL_PEERTOKEN` + `SecCodeCheckValidity`; signed `Coffer.app --daemon` SHALL resolve home via `getpwuid_r(getuid())` (never `$HOME`) and strip proxy/CA environment variables at startup.

### Requirement: Presence-gated approvals and no kill-switch
Signed builds SHALL never expose a global disable switch for approval checks. On macOS Tier 1, Touch ID approvals (new `secret://` bindings, secret reveal, `destructive` calls, policy downgrades) SHALL originate solely from `Coffer.app`, binding `(call_id, args_sha256, nonce)`; CLI SHALL not expose `approve` or `reject`.

### Requirement: Honest cross-platform security tiers
Coffer SHALL never silently fall back to an unencrypted `~/.coffer/master.key` file. `coffer status` SHALL report the active tier (`macos-hardened`, `linux-secret-service`, or `headless-passphrase`). On Linux without `Coffer.app`, approvals SHALL use `/dev/tty`-bound interactive passphrase verification.
