# Security Policy

## Threat Model (`v1.0.0+`)

Coffer assumes AI coding agents running on your machine (**Claude Code**, **OpenAI Codex**, **Antigravity**, and **OpenCode**) are **untrusted same-user processes** subject to prompt injection. Read the full threat model and explicit non-goals in [docs/security/threat-model.md](./docs/security/threat-model.md).

- **Capabilities, Never Keys**: Secrets (`secret://<name>`) are encrypted at rest with `XChaCha20-Poly1305` + `HKDF-SHA256` domain-separated subkeys (`K_secret_v2`, `K_grant_v2`, `K_seal_v2`) and AAD `"CF2\x01" || u32_be(len(ref)) || ref_bytes`. Plaintext is injected strictly in memory at tool/proxy execution time after verifying a canonical sealed destination binding.
- **Physical Privilege Split (macOS Tier 1)**: Only the signed, notarized `Coffer.app` bundle (`--daemon` and GUI, `dev.coffer.desktop`) holds `keychain-access-groups` and `LAContext` Touch ID access. `coffer` CLI, `coffer mcp-shim`, `coffer-proxy`, and external channel bridge plugins carry **zero Keychain entitlements** and never link `Security.framework`.
- **Hardened Control Plane & Proxy**:
  - Control plane listens on Unix Domain Socket `~/.coffer/run/daemon.sock` inside a `0700` directory with same-UID `getpeereid` and signed-app `LOCAL_PEERTOKEN` + `SecCodeCheckValidity` attestation (no browser Web UI, no TCP control plane in release builds).
  - Signed macOS `Coffer.app --daemon` resolves home via `getpwuid_r(getuid())` (never `$HOME`) and strips `HTTP_PROXY` / `HTTPS_PROXY` / `ALL_PROXY` / `SSL_CERT_FILE` / `NODE_EXTRA_CA_CERTS` at startup.
  - `coffer-proxy` (`127.0.0.1:38471`) receives provider keys strictly over an anonymous `socketpair()` FD, validates loopback `Host`, rejects any `Origin` header, requires a constant-time verified local bearer token, and exits via `kqueue` when the daemon terminates.
- **Tamper-Evident Risk Policy & Presence Boundary**: Per-operation risk overrides (`read` / `write` / `destructive`) and secret bindings live in `~/.coffer/local/policy/` sealed with `HMAC-SHA256` (fail-closed on tampering). `destructive` calls require parameter-bound (`args_sha256`) single-use `PresenceGrant` approval via Touch ID in `Coffer.app` — never via CLI or remote chat channels.
- **Authenticated Multi-Machine Sync**: Every sync commit is Ed25519 SSH-signed by a machine-local device key and verified against `local/sync/trusted.toml` before merge (`unverified_changes` fails closed). New devices pair via a 6-digit SAS code and Auth-mode HPKE keyshare gated by Touch ID. Pre-commit scans block plaintext secrets and mass-deletion circuit breakers halt runaway deletions.
- **Honest Security Tiers**: Coffer never silently falls back to an unencrypted `~/.coffer/master.key` file. `coffer status` reports the exact active tier (`macos-hardened` for signed builds or `headless-passphrase` otherwise).

## Reporting a Vulnerability

Please report security issues privately via GitHub Security Advisories on `wyx-sg/Coffer` rather than opening a public issue.
