# Security Audit Scope

A concise 2-page map of Coffer v2's security-critical surfaces, `unsafe` code inventory,
and cryptographic trust chains for external security researchers.
For attacker models and trust boundaries, see [`threat-model.md`](./threat-model.md).

## 1. Security Boundary Architecture

| Privilege Domain | Binary / Crate | Entitlements & Linkage | Trust Boundary |
|---|---|---|---|
| **Privileged Core** | `Coffer.app` (`crates/coffer-desktop`, `--daemon`) | macOS `keychain-access-groups`, `LAContext` Touch ID | Sole holder of master IKM, Keychain access, and approval signing (`admin.sock`). |
| **Zero-Privilege CLI** | `coffer` (`crates/coffer-cli`) | **Zero** Keychain entitlements; never links `Security.framework` | Talks over UDS (`agent.sock` for data plane); never exposes `approve`/`reject`. |
| **Zero-Privilege Proxy** | `coffer-proxy` (`crates/coffer-proxy`) | **Zero** Keychain entitlements; never links `Security.framework` | Receives hot routes over private `socketpair()`; strips `Origin`, requires loopback `Host` + local bearer token. |
| **Pure Crypto & Policy** | `crates/coffer-domain` | `#![forbid(unsafe_code)]`; zero I/O, network, env, or wall clock | Deterministic encryption framing, `.cfk` backup, risk evaluation, and `StreamMasker`. |

## 2. Core Cryptographic & Native Files to Audit

| Area | Primary File(s) | Key Invariants to Verify |
|---|---|---|
| **macOS Keychain, Touch ID & Peer Code Signing** | [`crates/coffer-infra/native/coffer_macos.m`](../../crates/coffer-infra/native/coffer_macos.m), [`crates/coffer-infra/src/macos_native.rs`](../../crates/coffer-infra/src/macos_native.rs) | `SecItemCopyMatching` / `SecItemDelete` scoped to team/bundle Data Protection Keychain (`kSecUseDataProtectionKeychain`); `LAContext` presence evaluation with bounded timeout; `LOCAL_PEERTOKEN` + `SecCodeCheckValidity` against signed `dev.coffer.desktop` requirement. |
| **Secret Vault & AEAD Framing (`CF2\x01`)** | [`crates/coffer-domain/src/crypto.rs`](../../crates/coffer-domain/src/crypto.rs), [`crates/coffer-infra/src/secret_store.rs`](../../crates/coffer-infra/src/secret_store.rs) | `HKDF-SHA256` domain-separated subkeys (`secrets`, `policy`, `bindings`, `approvals`); `XChaCha20-Poly1305` with canonical `secret://<ref>` authenticated in AAD (prevents ciphertext swap across secret names); `zeroize` on plaintext buffers. |
| **Encrypted Key Backup (`.cfk` v2)** | [`crates/coffer-domain/src/key_backup.rs`](../../crates/coffer-domain/src/key_backup.rs) | `Argon2id` KDF with bounded memory/time/parallelism limits (DoS resistant) + `XChaCha20-Poly1305` authenticating the full backup header and 12-hex master-key fingerprint; `Zeroizing` return buffers; `0600` atomic write, overwrite refusal, presence-gated export/import. |
| **Outbound TLS & SSRF Guard** | [`crates/coffer-app/src/outbound_url.rs`](../../crates/coffer-app/src/outbound_url.rs), [`crates/coffer-infra/src/http_tools.rs`](../../crates/coffer-infra/src/http_tools.rs), [`crates/coffer-infra/src/mcp_http.rs`](../../crates/coffer-infra/src/mcp_http.rs), [`crates/coffer-infra/src/providers.rs`](../../crates/coffer-infra/src/providers.rs) | Non-loopback targets carrying `secret://` credentials enforce `https://` unless explicitly opted in via `allow_insecure_http = true` (highlighted in approval summaries); cloud metadata endpoints (`169.254.169.254`, `fd00:ec2::254`, `metadata.google.internal`) and Coffer's own `coffer-proxy` listen port are unconditionally blocked. |
| **UDS Authentication & Route Split** | [`crates/coffer-infra/src/uds_auth.rs`](../../crates/coffer-infra/src/uds_auth.rs), [`crates/coffer-daemon/src/router_guard.rs`](../../crates/coffer-daemon/src/router_guard.rs) | `0700` `run/` directory; `getpeereid` same-UID check + `LOCAL_PEERPID`; strict split between `agent.sock` (data plane) and `admin.sock` (control plane) with signed peer validation on high-risk admin mutations. |
| **Stream Masking & Output Spill** | [`crates/coffer-domain/src/secret_masking.rs`](../../crates/coffer-domain/src/secret_masking.rs), [`crates/coffer-infra/src/tool_output.rs`](../../crates/coffer-infra/src/tool_output.rs) | Aho-Corasick streaming redaction across arbitrary chunk boundaries (raw + URL-encoded + Base64 variants `>= 8` bytes); masking runs *before* oversized output spills atomically (`0600`) to `local/tmp/tool-outputs/`. |
| **Sync Signing, Rotation Recovery & HPKE Key Sharing** | [`crates/coffer-infra/src/sync/identity.rs`](../../crates/coffer-infra/src/sync/identity.rs), [`crates/coffer-infra/src/sync/verify.rs`](../../crates/coffer-infra/src/sync/verify.rs), [`crates/coffer-infra/src/sync/pair_codec.rs`](../../crates/coffer-infra/src/sync/pair_codec.rs), [`crates/coffer-infra/src/sync/trust.rs`](../../crates/coffer-infra/src/sync/trust.rs), [`crates/coffer-infra/src/sync/rotate_recovery.rs`](../../crates/coffer-infra/src/sync/rotate_recovery.rs) | Ed25519 SSH commit signing verified via `git -c gpg.ssh.allowedSignersFile=...` (never trusts unsigned or unknown-signer commits); X25519 + ChaCha20-Poly1305 HPKE authenticated pairing bound to out-of-band SAS code; atomic `0600` rotation transaction marker with `coffer secret recover-rotation`; git commands disable hooks, fsmonitor, and credential helpers ([`sync/git.rs`](../../crates/coffer-infra/src/sync/git.rs)). |

## 3. Complete `unsafe` Code Inventory

`crates/coffer-domain` enforces `#![forbid(unsafe_code)]`. All other crates enforce
`unsafe_code = "warn"` with `-D warnings` and `scripts/check_harness_hygiene.py`
ratcheting every `#[allow(unsafe_code)]` site. Only **8 production files** contain `unsafe`:

| File | Sites | Exact Purpose |
|---|---:|---|
| [`crates/coffer-infra/src/macos_native.rs`](../../crates/coffer-infra/src/macos_native.rs) | 6 | FFI `extern "C"` declarations and calls into `native/coffer_macos.m` (Keychain load/store/delete, Touch ID evaluate, UDS peer code-signing verify). |
| [`crates/coffer-infra/src/parent_death.rs`](../../crates/coffer-infra/src/parent_death.rs) | 5 | `libc::socketpair` + `FD_CLOEXEC`, `UnixStream::from_raw_fd`, `libc::getppid`, and macOS `kqueue`/`EVFILT_PROC` (`NOTE_EXIT`) parent-death watch for `coffer-proxy`. |
| [`crates/coffer-infra/src/uds_auth.rs`](../../crates/coffer-infra/src/uds_auth.rs) | 3 | `libc::getpeereid`, `getsockopt(LOCAL_PEERPID)`, and `libc::geteuid` for UDS peer credential extraction. |
| [`crates/coffer-infra/src/proxy_supervisor.rs`](../../crates/coffer-infra/src/proxy_supervisor.rs) | 2 | `CommandExt::pre_exec` clearing `FD_CLOEXEC` solely on the child end of the private config `socketpair` fd. |
| [`crates/coffer-infra/src/platform_security.rs`](../../crates/coffer-infra/src/platform_security.rs) | 1 | `libc::getuid` + `libc::getpwuid_r` to resolve the real user home directory without trusting `$HOME`. |
| [`crates/coffer-infra/src/env_hardening.rs`](../../crates/coffer-infra/src/env_hardening.rs) | 1 | `std::env::remove_var` at daemon startup (single-threaded, before tokio runtime starts) to strip `HTTP_PROXY`/`SSL_CERT_FILE`. |
| [`crates/coffer-infra/src/instance_lock.rs`](../../crates/coffer-infra/src/instance_lock.rs) | 1 | `libc::flock(LOCK_EX | LOCK_NB)` single-daemon advisory lock. |
| [`crates/coffer-cli/src/run_cmd.rs`](../../crates/coffer-cli/src/run_cmd.rs) | 1 | `libc::kill` signal propagation to the supervised child process in `coffer run`. |

*(Test-only `unsafe` exists in `crates/coffer-daemon/tests/red_team_security.rs` for isolated env manipulation.)*

## 4. macOS Release Platform Boundaries & `macOSPrivateApi` Audit

- **Deployment target (`minos <= 13.0`)**: `scripts/package-macos.sh` and `scripts/build-cli-artifacts.sh` export `MACOSX_DEPLOYMENT_TARGET=13.0` matching `minimumSystemVersion: "13.0"` in `crates/coffer-desktop/src-tauri/tauri.conf.json`. `scripts/verify-macos-release.sh` and `scripts/build-cli-artifacts.sh` inspect `otool -l` (`LC_BUILD_VERSION` / `minos`) on `Coffer`, `coffer`, and `coffer-proxy` and fail closed if `minos > 13.0`.
- **`macOSPrivateApi: true` justification**: `crates/coffer-desktop/src-tauri/tauri.conf.json` sets `"macOSPrivateApi": true` (paired with Tauri's `"macos-private-api"` feature in `crates/coffer-desktop/src-tauri/Cargo.toml`) solely so the borderless Menu Bar popover window (`"label": "menubar"`, `"decorations": false`, `"transparent": true`) renders a transparent `WKWebView` background without opaque square corners. Coffer's own Rust and Objective-C code (`crates/coffer-infra/native/coffer_macos.m`) uses only public Apple frameworks/APIs; official releases ship exclusively via Developer ID notarization and Homebrew Cask (not the Mac App Store). Remove both flags as soon as Tauri provides a public transparent `WKWebView` API.

## 5. High-Value Audit Checklists & Regression Suites

- **Red-team security suite**: `cargo test -p coffer-daemon --test red_team_security`
- **Sync crypto & pairing suite**: `cargo test -p coffer-infra sync::tests_crypto`
- **Linkage & entitlement verification**:
  `otool -L target/release/coffer` and `otool -L target/release/coffer-proxy` must never list `Security.framework`, and `otool -l` must verify `LC_BUILD_VERSION` `minos <= 13.0`.
- **Vulnerability disclosure**: Report findings privately via [GitHub Security Advisories](https://github.com/wyx-sg/Coffer/security/advisories/new) (see [`SECURITY.md`](../../SECURITY.md)).
