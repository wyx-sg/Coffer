# Axrel Threat Model

> Related: [SECURITY.md](../../SECURITY.md) · [Audit Scope](./audit-scope.md) · [ADR-0003](../decisions/0003-macos-privilege-split-and-proxy-socketpair.md) · [ADR-0008](../decisions/0008-crypto-framing-cf2-and-sealed-local-policy.md) · [ADR-0009](../decisions/0009-channels-isolation-and-external-bridge.md)

Axrel is personal, local-first workstation infrastructure for macOS on Apple Silicon. Its security design focuses on one concrete, high-probability failure mode: **a prompt-injected or misbehaving local AI coding agent running under your own macOS user account**.

## 1. Protected Assets

| Asset | Storage / Location | Security Objective |
|---|---|---|
| Vault master key (32 bytes) | macOS Keychain (`dev.axrel.v2.master-key`, account `master-ikm-v2`, release) scoped to `Axrel.app` | Never readable by CLI, proxy, MCP shim, or same-UID agents |
| X25519 pairing private key (32 bytes) | macOS Keychain (`dev.axrel.v2.master-key`, account `pairing-x25519-v1`, release) scoped to `Axrel.app` | Never derived from plaintext `device.seed`; same-UID agents cannot decrypt historical `.axrel/keyshares/*.bin` from Git |
| Encrypted secrets | `~/.axrel/vault/secrets/<name>.enc` (`CF2\x01`) | Confidentiality, integrity, and cryptographic binding to `secret://<name>` |
| In-memory decrypted credentials | Daemon memory and `axrel-proxy` memory (via `socketpair()`) | Injected only into approved canonical destinations; never logged or returned to agents |
| Risk policy & destination bindings | `~/.axrel/local/policy/tools.sealed.json` & `bindings.sealed.json` | Integrity against same-UID tampering (fail-closed) |
| Vault integrity & Git history | `~/.axrel/vault/` + private Git remote | Protection against unsigned/unknown-machine commits, history rollback, accidental bulk deletion, and plaintext secret leaks |
| Human approval authority | `LAContext` Touch ID in signed `Axrel.app` | Parameter-bound human confirmation that cannot be bypassed by agents, CLI, or chat channels |

## 2. Threat Assumptions

Axrel explicitly defends against:

1. **Prompt-injected same-UID coding agents** (Claude Code, Codex, Antigravity, OpenCode) able to execute shell commands, read/write files under `~/.axrel/`, call `axrel` CLI or UDS endpoints, and craft arbitrary HTTP/MCP tool arguments.
2. **Malicious or compromised upstream MCP servers** attempting tool-annotation "rug pulls" (lowering a previously destructive/write tool's declared annotation to `read`) or returning leaked credential strings.
3. **Browser-based cross-origin / DNS-rebinding attacks** targeting the local loopback LLM proxy (`127.0.0.1:38471`).
4. **Tampered or compromised Git remote repositories** injecting unsigned commits, unknown-machine commits, rewritten history, or path-escaping symlinks.
5. **Compromised or spoofed remote chat channels** (Telegram, SeaTalk, external bridge) attempting to escalate privileges or bypass Touch ID.

## 3. Core Mitigations

### 3.1 Physical Privilege Split & Hardened Control Plane

- **Privileged domain (`Axrel.app`)**: Only the signed, notarized `Axrel.app` bundle (`dev.axrel.desktop`, compiled with `axrel-infra/macos-privileged`) holds `keychain-access-groups` and `LAContext` Touch ID access.
- **Zero-Keychain domain**: `axrel` CLI, `axrel mcp-shim`, `axrel-proxy`, and external channel bridges carry zero Keychain entitlements and never link `Security.framework` (verified in CI and release checks via `otool -L`). CLI never exposes `approve` or `reject`.
- **UDS-only control plane**: The daemon listens on three Unix Domain Sockets inside a `0700` `~/.axrel/run/` directory — `agent.sock` (data plane, with compatibility `daemon.sock` symlink), `group.sock` (connection-level isolated group-chat data plane), and `admin.sock` (control plane) — all enforcing same-UID `getpeereid`. In signed release builds (`macos-privileged` + `AXREL_TEAM_ID`), `Axrel.app` and `--daemon` perform bidirectional `LOCAL_PEERTOKEN` + `SecCodeCheckValidity` attestation against `dev.axrel.desktop` and the release Team ID, and `admin.sock` default-denies all non-`GET`/`HEAD` requests from unsigned peers. Release builds expose zero TCP control-plane ports (`--e2e-tcp-port` compiles only under `feature = "e2e"`).
- **Hardened startup**: Signed `Axrel.app --daemon` resolves the OS home directory via `getpwuid_r(getuid())` (never trusting `$HOME`) and strips proxy/CA override variables (`HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`, lowercase variants, `SSL_CERT_FILE`, `SSL_CERT_DIR`, `CURL_CA_BUNDLE`, `REQUESTS_CA_BUNDLE`, `NODE_EXTRA_CA_CERTS`) at single-threaded startup.
- **Honest security tiers**: Axrel never silently falls back to a plaintext `~/.axrel/master.key` file. `axrel status` reports `macos-hardened` (signed privileged build) or `headless-passphrase` otherwise; non-GUI headless sessions fail closed on hardware presence checks.

### 3.2 Cryptography, Sealed Policy & Canonical Destination Bindings

- **Domain-separated subkeys (`HKDF-SHA256`)**: The 32-byte root master key derives `K_secret_v2`, `K_grant_v2`, and `K_seal_v2` (`crates/axrel-domain/src/crypto.rs`).
- **Ref-bound AEAD (`CF2\x01`)**: `vault/secrets/<name>.enc` uses `XChaCha20-Poly1305` (24-byte random nonce) with AAD `"CF2\x01" || u32_be(len(name)) || name_bytes`, preventing cross-file ciphertext swapping between secrets.
- **HMAC-sealed local policy (fail-closed)**:
  - `local/policy/tools.sealed.json` (`axrel-policy-seal/v1`) seals per-tool risk overrides, anti-rug-pull `observed_risk` baselines, `disabled_tools`, and `tool_reach`. Tampering fails closed to `RiskLevel::Destructive`.
  - `local/policy/bindings.sealed.json` (`axrel-secret-bindings-seal/v1`) seals approved destinations. Tampering fails closed to zero granted bindings.
- **Canonical destination bindings**: Before decrypting a secret, the daemon verifies a sealed binding for the exact canonical target:
  - Provider: `provider:<name>@<scheme>://<host>:<port>`
  - HTTP tool: `http:<group>:<env>@<scheme>://<host>:<port>` (outbound HTTP uses `no_proxy()` and `redirect::Policy::none()` to prevent SSRF/redirect leakage; `Host` header overrides are forbidden)
  - MCP stdio: `mcp:<name>:stdio:<sha256_first_16_bytes(command, args, env_keys_and_plain_values)>`
  - MCP HTTP: `mcp:<name>:http:<scheme>://<host>:<port><path>`
  - Local child process: `local_process:<argv0>@<cwd>` scoped TTL binding (default 15 minutes; legacy unscoped `local_process` also recognized for compatibility; see Section 4)

### 3.3 Human Presence & Single-Use `PresenceGrant`

- Touch ID (`LAContext`) in signed `Axrel.app` gates destructive tool calls, new `secret://` destination bindings, risk policy downgrades, secret reveal, `.cfk` key export/import, HPKE pairing approval, and master-key rotation.
- Signed release builds expose **no global kill-switch** for approvals. Presence prompts enforce single-flight locking (`presence_busy`), rate limiting (`5` requests per `60s` window -> `presence_rate_limited`), and a `60s` timeout (`presence_timeout`).
- Approvals mint an HMAC-SHA256 `PresenceGrant` (`K_grant_v2`) binding `(approval_id, kind, target_digest, nonce, expires_at)` where `target_digest` is the canonical SHA-256 of `(tool_uid, canonical_target, canonical_json(args))`. Grants are atomically consumed once in `runs.db` to prevent replay or TOCTOU argument swapping.
- Remote chat channels (`Telegram`, `SeaTalk`, external bridges) cannot approve or resolve hardware-presence requests.

### 3.4 Local Proxy Isolation

- `axrel-proxy` receives decrypted provider API keys solely over an inherited anonymous `socketpair()` descriptor from the daemon (never via disk, env, or CLI flags) and exits immediately on daemon termination via macOS `kqueue` (`EVFILT_PROC` / `NOTE_EXIT`).
- Every HTTP request must present a loopback `Host` header, carry **no** `Origin` header, and match a local bearer token via constant-time comparison. Inbound auth/trace/task/hop-by-hop headers are stripped before upstream forwarding (`no_proxy()`, redirects disabled).

### 3.5 Multi-Machine Sync Trust

- Every sync commit is SSH-signed by a machine-local Ed25519 key derived from `local/sync/device.seed` (`0600`, never synced). Incoming commits are verified against HMAC-sealed `local/sync/trusted.toml` (`trusted.mac`) before merging; unsigned, tampered, or unknown-machine commits halt with `unverified_changes`.
- Device pairing uses a deterministic 6-digit SAS code and Auth-mode HPKE (`X25519HkdfSha256` / `HkdfSha256` / `ChaCha20Poly1305`) whose X25519 private key lives exclusively in macOS Data Protection Keychain (`pairing-x25519-v1`, independent of `device.seed`). Both pairing approval and keyshare consumption are gated by Touch ID in `Axrel.app`, keyshares are deleted after consumption, and retired master-key fingerprints are recorded in HMAC-sealed `trusted.toml` to block rollback replay (see [ADR-0011](../decisions/0011-keychain-isolated-hpke-pairing-and-transactional-key-rotation.md)).
- Pre-commit plaintext secret scanning, deletion circuit breakers (`>= 20` files or `>= 5` files `> 50%` of an area), rollback detection (`remote_rewritten`), symlink containment checks (`sync_unsafe_symlink`), and credential-URL rejection protect the vault continuously.

## 4. Non-Goals & Known Boundaries

Axrel states its security limits explicitly:

1. **`tool_reach` is a UX noise-reduction boundary, not a hard same-UID isolation boundary.** Per-tool agent reach (`PolicyDocument.tool_reach`) filters search and invocation based on the caller's `x-axrel-agent` HTTP header (populated by `axrel mcp-shim --agent <id>`). Because any same-UID local process can connect to `agent.sock` and omit or spoof `x-axrel-agent`, do **not** rely on `tool_reach` to isolate untrusted agents from sensitive tools — use per-tool `destructive` risk, secret destination bindings, or `disabled_tools` instead.
2. **`local_process` binding semantics (`axrel run`).** Approving a scoped `local_process:<argv0>@<cwd>` TTL binding authorizes `/v1/secrets/resolve` to return that secret to `axrel run` for injection into a local child process (auditing `argv0` and `cwd`, and masking values `>= 8` bytes on stdout/stderr unless `--no-masking` is passed). Because `/v1/secrets/resolve` accepts caller-asserted `argv0`/`cwd` over `agent.sock`, any same-UID process can supply matching values while the TTL binding is active. Prefer scoped `provider:`, `http:`, or `mcp:` bindings whenever possible; bind `local_process` only to secrets intended for local shell/CLI usage.
3. **Plaintext non-secret vault files in private Git remotes.** End-to-end encrypted Git remotes are deferred ([ADR-0007](../decisions/0007-sync-e2e-encrypted-remote-deferred.md)). Only `vault/secrets/*.enc` and pairing keyshares are encrypted in Git; `knowledge/`, `skills/`, `http-tools/`, `mcp.toml`, and `providers.toml` are plaintext in your private Git repository. Keep strictly machine-local files out of sync via `.git/info/exclude`.
4. **Out-of-scope adversaries.** Root/administrator compromise, malicious kernel/OS modifications, hardware attacks, and an adversary with unlocked physical access and enrolled Touch ID/passcode are outside Axrel's threat model.
