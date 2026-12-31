# Axrel Architecture Overview

> Lasting constitution: [principles.md](./principles.md) · UI/UX bar: [design-principles.md](./design-principles.md) · Decision records: [docs/decisions/](../decisions/README.md) · Behavioral contracts: `openspec/specs/*/spec.md`.

Axrel is a local-first AI agent control plane, tool gateway, zero-copy LLM proxy, and encrypted secret vault written in Rust. Official releases target **macOS on Apple Silicon (`arm64`)** (see [ADR-0002](../decisions/0002-apple-silicon-macos-only.md)).

## 1. Core Pillars

1. **Tool Gateway (`axrel tool` / `axrel mcp-shim`)**: Aggregates upstream stdio and Streamable-HTTP MCP servers (tools, prompts, resources) alongside declarative TOML HTTP tool groups (`vault/http-tools/*.toml`, with named `test` / `live` environments) into a single `{namespace}:{name}` catalog. Discovery uses two-hop BM25F-lite search (`Recall@3 >= 85%`) with CJK bigram tokenization, schema parameter indexing, and bilingual synonyms. Every call enforces HMAC-sealed per-tool enable/risk/reach policy and reports explicit `request_state` (`not_sent | sent_unknown | completed`).
2. **Secret Boundary**: Credentials (`secret://<name>`) are encrypted at rest with `XChaCha20-Poly1305` and `HKDF-SHA256` domain-separated subkeys (`CF2\x01` framing with `ref`-bound AAD) and injected strictly in memory. Every new secret destination binding (`provider:<name>@origin`, `mcp:<name>:…`, `http:<group>:<env>@origin`, `local_process`), destructive call, secret reveal, key export/import, and risk policy downgrade requires human presence verification via Touch ID (`LAContext`) in signed `Axrel.app`.
3. **Zero-Copy Local LLM Proxy (`axrel-proxy`)**: Loopback byte-passthrough streaming proxy on `127.0.0.1:38471` (`38472` in debug builds) for Anthropic, OpenAI, and Gemini. Enforces strict loopback `Host` validation, rejects any `Origin` header, requires a constant-time verified local bearer token, strips hop-by-hop and client auth headers, and streams SSE responses unmodified while recording raw token/cache/TTFT telemetry to SQLite.
4. **Four Non-Invasive Local Agent Hosts**: One declarative manifest (`crates/axrel-infra/src/agent_manifest.rs`) reconciles **Claude Code**, **OpenAI Codex**, **Antigravity**, and **OpenCode** — symlinking enabled skills and `axrel-guide`, injecting the `axrel` MCP gateway entry (with `--agent` identity), delivering `vault/instructions/global.md` via byte-preserving markers, and projecting providers into Claude Code, Codex, and OpenCode. Uninstalling or unsyncing Axrel leaves all four hosts working.
5. **Multi-Machine Vault Sync (`axrel sync`)**: Uses a single private Git repository per `vault_id` as transport, with Axrel enforcing Ed25519 SSH commit signing, HMAC-sealed `trusted.toml` verification, pre-commit plaintext secret scanning, deletion circuit breakers, `merge-tree` with deterministic newer-wins conflict records, `toml_edit` structured three-way merges for `mcp.toml`/`providers.toml`/`skills.toml`, and Keychain-isolated X25519/HPKE 6-digit SAS device pairing in `Axrel.app`.
6. **Calm Control Center Desktop App + Parity CLI**: Native macOS Menu Bar panel plus main window (seven object pages `Agents · Tools · Skills · Knowledge · Secrets · Providers · Channels`, sidebar `Sync`, footer `Settings`) backed by a zero-Keychain `axrel` CLI with full non-Touch-ID parity.

## 2. Runtime Topology & Trust Boundaries

Only the signed, notarized `Axrel.app` bundle (GUI and `--daemon`) holds macOS `keychain-access-groups` and `LAContext` Touch ID access. All other binaries — `axrel`, `axrel-proxy`, `axrel mcp-shim`, and channel bridge subprocesses — carry **zero Keychain entitlements** and never link `Security.framework`.

```mermaid
flowchart TB
  subgraph privileged["Privileged Domain (Signed Axrel.app, dev.axrel.desktop)"]
    GUI["Axrel.app GUI<br/>Menu Bar · 7 Object Pages · Sync · Settings<br/>LAContext Touch ID"]
    DAEMON["Axrel.app --daemon<br/>Axum HTTP/1.1 + SSE over UDS<br/>Keychain · HKDF KeySet · Policy · Approvals"]
  end

  subgraph unprivileged["Zero-Keychain Domain (Native Rust & Subprocesses)"]
    CLI["axrel CLI / axrel tool / axrel run"]
    SHIM["axrel mcp-shim (optional stdio MCP)"]
    PROXY["axrel-proxy (127.0.0.1:38471)<br/>Zero-copy Anthropic / OpenAI / Gemini SSE"]
    BRIDGE["Channel Bridges (External NDJSON / SeaTalk WS)"]
    AGENTS["Local AI Agents<br/>Claude Code · Codex · Antigravity · OpenCode"]
  end

  subgraph stores["Three Local Stores (~/.axrel, debug: ~/.axrel-v2)"]
    VAULT["vault/ (Git repo)<br/>http-tools · mcp.toml · providers.toml · skills · knowledge · secrets/*.enc"]
    LOCAL["local/ (machine-local, 0600/0700)<br/>policy/tools.sealed.json · bindings.sealed.json · sync/trusted.toml"]
    DB["runs.db (SQLite WAL, single writer)<br/>audit_log · proxy_usage · approvals · channels · sync_rounds"]
  end

  GUI -->|"UDS + LOCAL_PEERTOKEN + Presence"| DAEMON
  CLI -->|"UDS (agent.sock + admin.sock, 0700)"| DAEMON
  SHIM -->|"UDS (agent.sock / group.sock)"| DAEMON
  AGENTS -->|"CLI / stdio MCP"| CLI
  AGENTS -.->|"stdio MCP"| SHIM
  AGENTS -->|"Loopback HTTP + Bearer Token"| PROXY
  DAEMON -->|"Anonymous socketpair() FD (in-memory keys)"| PROXY
  DAEMON -->|"stdin/stdout NDJSON (whitelisted env)"| BRIDGE
  DAEMON --> VAULT
  DAEMON --> LOCAL
  DAEMON --> DB
```

### Data Flow Highlights

- **Control plane**: Dual Unix Domain Sockets inside a `0700` `~/.axrel/run/` directory — `agent.sock` (untrusted agent data plane), `group.sock` (group-turn restricted data plane), and `admin.sock` (privileged control plane), plus a compatibility `daemon.sock` symlink to `agent.sock` — all protected by same-UID `getpeereid` checks. In signed release builds (`macos-privileged` + `AXREL_TEAM_ID`), `Axrel.app` and `--daemon` perform bidirectional `LOCAL_PEERTOKEN` + `SecCodeCheckValidity` attestation against `dev.axrel.desktop` and `AXREL_TEAM_ID`, and `admin.sock` default-denies all non-`GET`/`HEAD` requests from unsigned peers. Release binaries expose zero TCP control-plane ports (`--e2e-tcp-port` compiles only under `#[cfg(feature = "e2e")]`).
- **Hardened startup**: Signed `Axrel.app --daemon` resolves the OS home directory via `getpwuid_r(getuid())` (never trusting `$HOME`) and strips untrusted proxy/CA environment variables (`HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`, `SSL_CERT_FILE`, `SSL_CERT_DIR`, `CURL_CA_BUNDLE`, `REQUESTS_CA_BUNDLE`, `NODE_EXTRA_CA_CERTS`) before spawning threads.
- **Proxy secret injection**: The daemon spawns `axrel-proxy` with an inherited anonymous `socketpair()` descriptor (`FD_CLOEXEC` cleared only for that FD in `pre_exec`) and pushes `ConfigSnapshot` frames containing decrypted provider API keys strictly in memory. `axrel-proxy` watches parent exit via macOS `kqueue` (`EVFILT_PROC` / `NOTE_EXIT`) and exits immediately when the daemon terminates or the control socket closes.
- **Presence & approvals**: Destructive tool calls, new secret destination bindings, risk policy downgrades, secret reveals, and key export/import/rotation gate on `Axrel.app` hardware presence. Approved requests mint HMAC-signed single-use `PresenceGrant` tokens (`K_grant_v2`) bound to `(approval_id, kind, target_digest, nonce, expires_at)` and atomically consumed in `runs.db`.

## 3. Crate Layering & Enforced Invariants

The Cargo workspace enforces strict unidirectional layering across 9 crates (8 in `default-members`; `axrel-desktop` is excluded from `default-members` so `make verify-fast` stays under 30 seconds without WebKit/Tauri).

```mermaid
flowchart BT
  DOMAIN["axrel-domain<br/>Pure types, crypto, BM25, policy, sync rules"]
  IPC["axrel-ipc<br/>Wire contracts (serde)"]
  APP["axrel-app<br/>Use-cases, ports, supervisor, governance"]
  SEATALK["axrel-channel-seatalk<br/>Optional SeaTalk adapter"]
  INFRA["axrel-infra<br/>OS adapters, SQLite, Git, Keychain, MCP, proxy"]
  PROXY["axrel-proxy<br/>Zero-Keychain LLM proxy binary"]
  DAEMON["axrel-daemon<br/>Axum UDS HTTP/1.1 + SSE library"]
  CLI["axrel-cli<br/>Zero-Keychain axrel CLI + mcp-shim"]
  DESKTOP["axrel-desktop<br/>Tauri 2 Axrel.app + React UI"]

  IPC --> DOMAIN
  APP --> DOMAIN
  APP --> IPC
  SEATALK --> APP
  SEATALK --> DOMAIN
  SEATALK --> IPC
  INFRA --> APP
  INFRA --> DOMAIN
  INFRA --> IPC
  INFRA -.->|"optional feature: seatalk"| SEATALK
  PROXY --> INFRA
  DAEMON --> APP
  DAEMON --> DOMAIN
  DAEMON --> INFRA
  DAEMON --> IPC
  CLI --> APP
  CLI --> DAEMON
  CLI --> DOMAIN
  CLI --> INFRA
  CLI --> IPC
  DESKTOP --> APP
  DESKTOP --> DAEMON
  DESKTOP --> DOMAIN
  DESKTOP --> INFRA
  DESKTOP --> IPC
```

| Crate | Role | Compile-Time / CI Hard Boundary |
|---|---|---|
| `crates/axrel-domain` | Pure types, `CF2\x01` AEAD & `.cfk` v2 crypto, BM25F-lite, HTTP tool rendering, risk policy, sync rules, KB/skill parsers | `#![forbid(unsafe_code)]`; `clippy.toml` bans `std::fs`, `std::net`, `std::process`, `std::env`, and wall-clock time |
| `crates/axrel-ipc` | Wire contracts shared by daemon, CLI, and desktop | Pure `serde` structs; zero Tauri/WebKit dependencies |
| `crates/axrel-app` | Use-cases, `supervisor`, channel/skill/KB/migration/secret/HTTP/MCP/tool-policy/sync-doctor/preferences rules, `ProviderProjector` ports | `clippy.toml` bans bare `tokio::spawn` and `std::thread::spawn`; zero `#[cfg(target_os)]` |
| `crates/axrel-channel-seatalk` | Optional isolated SeaTalk Open API adapter + zero-Keychain WebSocket subprocess supervisor | Behind Cargo feature `seatalk`; never leaks proprietary deps into core |
| `crates/axrel-infra` | OS/platform adapters: SQLite WAL (single writer), UDS auth, MCP stdio/HTTP transport, `git` CLI & sync engine, Keychain/`LAContext` (`macos-privileged` feature), proxy server/supervisor, launchd, channel runtime | Only non-GUI crate allowed `#[cfg(target_os)]` (enforced by `scripts/check_platform_cfg.py`) |
| `crates/axrel-proxy` | Standalone zero-Keychain `axrel-proxy` child binary | Zero Keychain entitlements; never links `Security.framework` |
| `crates/axrel-daemon` | Axum HTTP/1.1 + SSE router over UDS, single-instance flock, v1-layout guard, thin HTTP handlers | WebKit-free library; `--e2e-tcp-port` compiled only under `feature = "e2e"` |
| `crates/axrel-cli` | Zero-Keychain `axrel` CLI, `axrel tool`, `axrel run`, `axrel mcp-shim` | Zero Keychain entitlements; never links `Security.framework`; no `approve`/`reject` subcommands on macOS |
| `crates/axrel-desktop` | Tauri 2 shell (`Axrel.app`, enables `axrel-infra/macos-privileged`) + Warm Stone/Obsidian React UI | Sole holder of `keychain-access-groups` & Touch ID; excluded from `default-members` and `make verify-fast` |

### Automated Workspace Gates

- **Clippy & lints**: `[workspace.lints.clippy]` denies `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `await_holding_lock`, `await_holding_refcell_ref`, `clone_on_ref_ptr`, and `cognitive_complexity`.
- **File size cap**: `scripts/check_file_sizes.py` enforces `<= 400` lines per Rust source file.
- **Platform isolation**: `scripts/check_platform_cfg.py` forbids `cfg(target_os)` outside `axrel-infra` and `axrel-desktop`.
- **Spec & doc gates**: `scripts/check_specs.py` enforces OpenSpec structure and the 400-character Requirement cap; `scripts/check_docs.py` validates relative links, ADR indexing/structure, and removed-term blacklists.
- **License & binary gates**: `cargo deny check` (`deny.toml`) enforces MIT compatibility and blocks GPL/AGPL transitive crates; CI verifies `otool -L` on `axrel` and `axrel-proxy` never links `Security.framework`.

## 4. Three Local Stores

State defaults to `~/.axrel` in release builds and `~/.axrel-v2` in debug builds (`debug_assertions`):

| Store | Path | Synced via Git? | Contents |
|---|---|---|---|
| **Vault** | `~/.axrel/vault/` | Yes (private Git repo) | `http-tools/*.toml`, `mcp.toml`, `providers.toml`, `skills/`, `skills.toml`, `knowledge/`, `instructions/global.md`, `secrets/*.enc`, `.axrel/` sync metadata |
| **Local State** | `~/.axrel/local/` | Never (machine-local, `0600`/`0700`) | `policy/tools.sealed.json`, `policy/bindings.sealed.json`, `agents.toml`, `channels.toml`, `preferences.toml`, `experiments.toml`, `tool-envs.json`, `sync/` (`device.seed`, `device_signing_key`, `trusted.toml`, `state.toml`, `holds/`), `config-backups/`, derived `kb-index.db` |
| **Runtime DB** | `~/.axrel/runs.db` | Never (SQLite WAL) | Single-writer SQLite database (linear schema V1–V6): `audit_log`, `proxy_usage`, `remote_sessions`, `mcp_invocations`, `approvals`, `provider_health`, `channel_*`, `sync_rounds`, `sync_round_files`, `schema_migrations` |

## 5. Key Architecture Decisions (Why This, Not That)

Every lasting architectural, cryptographic, and product-scope trade-off is recorded with explicit **Alternatives Considered** in [docs/decisions/README.md](../decisions/README.md):

| Area | Chosen Design | Key Rejected Alternatives | ADR |
|---|---|---|---|
| Licensing | MIT (`v1.0.0+`) + `cargo-deny` | Retaining `AGPL-3.0` on developer workstations | [ADR-0001](../decisions/0001-project-license-is-mit.md) |
| Platform | macOS Apple Silicon (`arm64`, 13.0+) | Intel/Linux/Windows parity without Touch ID + Keychain | [ADR-0002](../decisions/0002-apple-silicon-macos-only.md) |
| Privilege Split | Privileged `Axrel.app` + zero-Keychain CLI/proxy + `socketpair()` | Shared privileged binary; env/file key passing | [ADR-0003](../decisions/0003-macos-privilege-split-and-proxy-socketpair.md) |
| Tool Gateway & Scope | Pull-not-push Top-3 search; no Memory / built-in editors | Push-all MCP schemas; implicit agent memory; UI editors | [ADR-0004](../decisions/0004-pull-not-push-tool-gateway-and-no-memory.md) |
| Vault Sync | Single private Git repo + newer-wins + Ed25519 trust | Hosted cloud; Dropbox/iCloud; blocking Git conflicts | [ADR-0005](../decisions/0005-vault-sync-git-transport-and-newer-wins.md) |
| Local-Only Excludes | `.git/info/exclude` + `backup/*.sql` ignored | Multi-repo splits; forced Git history rewrites | [ADR-0006](../decisions/0006-sync-local-only-boundaries.md) |
| Encrypted Remotes | Deferred beyond `v1.0.0` (secrets stay `CF2\x01`) | Mandatory `git-remote-gcrypt`; bespoke Git crypto | [ADR-0007](../decisions/0007-sync-e2e-encrypted-remote-deferred.md) |
| Secret & Policy Crypto | `CF2\x01` `XChaCha20-Poly1305` + HKDF subkeys + HMAC seals | Unauthenticated Fernet; AES-GCM 96-bit nonces; unsealed policy | [ADR-0008](../decisions/0008-crypto-framing-cf2-and-sealed-local-policy.md) |
| Channels | External NDJSON bridge + optional `seatalk` crate + local Touch ID | Compiling proprietary SDKs into core; remote chat approvals | [ADR-0009](../decisions/0009-channels-isolation-and-external-bridge.md) |
| Control Plane | Triple UDS (`agent`/`group`/`admin`) + `LOCAL_PEERTOKEN` | Localhost TCP; header-based roles; `LOCAL_PEERPID` | [ADR-0010](../decisions/0010-triple-uds-control-plane-and-bidirectional-peer-attestation.md) |
| Pairing & Rotation | Keychain `pairing-x25519-v1` + Touch ID UI + dual-MAC rotation | Deriving pairing key from `device.seed`; CLI pairing; silent recovery | [ADR-0011](../decisions/0011-keychain-isolated-hpke-pairing-and-transactional-key-rotation.md) |
| Runtime & Storage | 9-crate Rust DAG + single-writer SQLite WAL + Tauri 2 shell | Python monolith; Electron; storing vault files in SQLite | [ADR-0012](../decisions/0012-rust-workspace-layering-and-single-writer-sqlite.md) |
| Hosts & Search | Non-invasive host manifests + in-process BM25F-lite (CJK) | Wrapper CLIs; destructive config edits; cloud/ONNX embeddings | [ADR-0013](../decisions/0013-non-invasive-agent-reconciliation-and-bm25f-tool-discovery.md) |
| LLM Proxy | Zero-copy loopback passthrough + raw token/cache telemetry | Protocol translation (LiteLLM-style); `HTTPS_PROXY` MITM CA; USD price tables | [ADR-0014](../decisions/0014-zero-copy-loopback-llm-proxy-without-protocol-translation.md) |

See [docs/protocols/vault-formats.md](../protocols/vault-formats.md) for exact schemas and [docs/security/threat-model.md](../security/threat-model.md) for the complete security boundary analysis.
