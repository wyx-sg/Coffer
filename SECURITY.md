# Security Policy

## Threat Model (`v2` / `v1.0.0+`)

Coffer assumes AI coding agents running on your machine (Claude Code, Codex, Gemini) are **untrusted same-user processes** subject to prompt injection.

- **Capabilities, Never Keys**: Secrets (`secret://<name>`) are encrypted at rest with `XChaCha20-Poly1305` + `HKDF-SHA256` domain-separated subkeys (`K_secret_v2`, `K_grant_v2`, `K_seal_v2`) and AAD `"CF2\x01" || u32_be(len(ref)) || ref_bytes`. Plaintext is injected strictly in memory at tool/proxy execution time.
- **Physical Privilege Split (macOS Tier 1)**: Only the signed, notarized `Coffer.app` bundle (`--daemon` and GUI) holds `keychain-access-groups` and `LAContext` Touch ID access. `coffer` CLI, `coffer mcp-shim`, `coffer-proxy`, and external channel bridge plugins carry **zero Keychain entitlements**.
- **Hardened Control Plane & Proxy**:
  - Control plane listens on Unix Domain Socket `~/.coffer/run/daemon.sock` inside a `0700` directory (no browser Web UI, no TCP control plane in release builds).
  - Signed macOS `Coffer.app --daemon` resolves home via `getpwuid_r(getuid())` (never `$HOME`) and strips `HTTP_PROXY` / `HTTPS_PROXY` / `SSL_CERT_FILE` / `NODE_EXTRA_CA_CERTS` at startup.
  - `coffer-proxy` (`127.0.0.1:38471`) validates loopback `Host`, rejects any `Origin` header, and requires a local bearer token.
- **Tamper-Evident Risk Policy**: Per-operation risk overrides (`read` / `write` / `destructive`) live in `~/.coffer/local/policy/` sealed with `HMAC-SHA256` (fail-closed to `destructive` on tampering). `destructive` calls require parameter-bound (`args_sha256`) human approval.
- **Honest Cross-Platform Tiers**: Coffer never silently falls back to an unencrypted `~/.coffer/master.key` file. `coffer status` reports the exact active tier (`macos-hardened`, `linux-secret-service`, or `headless-passphrase`).

## Reporting a Vulnerability

Please report security issues privately via GitHub Security Advisories on `wyx-sg/Coffer` rather than opening a public issue.
