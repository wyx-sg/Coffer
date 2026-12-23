# Coffer Architecture Overview

> Lasting constitution: [principles.md](./principles.md) · UI/UX bar: [design-principles.md](./design-principles.md) · Decision records: [docs/decisions/](../decisions/README.md) · Behavioral contracts: `openspec/specs/*/spec.md`.

Coffer is a local-first AI agent control plane, tool gateway, zero-copy LLM proxy, and encrypted secret vault written in Rust. Official releases target **macOS on Apple Silicon (`arm64`)** (see [ADR-0002](../decisions/0002-apple-silicon-macos-only.md)).

## 1. Core Pillars

1. **Tool Gateway (`coffer tool` / `coffer mcp-shim`)**: Aggregates upstream stdio and Streamable-HTTP MCP servers (tools, prompts, resources) alongside declarative TOML HTTP tool groups (`vault/http-tools/*.toml`, with named `test` / `live` environments) into a single `{namespace}:{name}` catalog. Discovery uses two-hop BM25F-lite search (`Recall@3 >= 85%`) with CJK bigram tokenization, schema parameter indexing, and bilingual synonyms. Every call enforces HMAC-sealed per-tool enable/risk/reach policy and reports explicit `request_state` (`not_sent | sent_unknown | completed`).
2. **Secret Boundary**: Credentials (`secret://<name>`) are encrypted at rest with `XChaCha20-Poly1305` and `HKDF-SHA256` domain-separated subkeys (`CF2\x01` framing with `ref`-bound AAD) and injected strictly in memory. Every new secret destination binding (`provider:<name>@origin`, `mcp:<name>:…`, `http:<group>:<env>@origin`, `local_process`), destructive call, secret reveal, key export/import, and risk policy downgrade requires human presence verification via Touch ID (`LAContext`) in signed `Coffer.app`.
3. **Zero-Copy Local LLM Proxy (`coffer-proxy`)**: Loopback byte-passthrough streaming proxy on `127.0.0.1:38471` (`38472` in debug builds) for Anthropic, OpenAI, and Gemini. Enforces strict loopback `Host` validation, rejects any `Origin` header, requires a constant-time verified local bearer token, strips hop-by-hop and client auth headers, and streams SSE responses unmodified while recording raw token/cache/TTFT telemetry to SQLite.
4. **Four Non-Invasive Local Agent Hosts**: One declarative manifest (`crates/coffer-infra/src/agent_manifest.rs`) reconciles **Claude Code**, **OpenAI Codex**, **Antigravity**, and **OpenCode** — symlinking enabled skills and `coffer-guide`, injecting the `coffer` MCP gateway entry (with `--agent` identity), delivering `vault/instructions/global.md` via byte-preserving markers, and projecting providers into Claude Code, Codex, and OpenCode. Uninstalling or unsyncing Coffer leaves all four hosts working.
5. **Multi-Machine Vault Sync (`coffer sync`)**: Uses a single private Git repository per `vault_id` as transport, with Coffer enforcing Ed25519 SSH commit signing, local `trusted.toml` verification, pre-commit plaintext secret scanning, deletion circuit breakers, `merge-tree` with deterministic newer-wins conflict records, `toml_edit` structured three-way merges for `mcp.toml`/`providers.toml`/`skills.toml`, and X25519/HPKE 6-digit SAS device pairing.
6. **Calm Control Center Desktop App + Parity CLI**: Native macOS Menu Bar panel plus main window (seven object pages `Agents · Tools · Skills · Knowledge · Secrets · Providers · Channels`, sidebar `Sync`, footer `Settings`) backed by a zero-Keychain `coffer` CLI with full non-Touch-ID parity.

## 2. Runtime Topology & Trust Boundaries

Only the signed, notarized `Coffer.app` bundle (GUI and `--daemon`) holds macOS `keychain-access-groups` and `LAContext` Touch ID access. All other binaries — `coffer`, `coffer-proxy`, `coffer mcp-shim`, and channel bridge subprocesses — carry **zero Keychain entitlements** and never link `Security.framework`.

```mermaid
flowchart TB
  subgraph privileged["Privileged Domain (Signed Coffer.app, dev.coffer.desktop)"]
    GUI["Coffer.app GUI<br/>Menu Bar · 7 Object Pages · Sync · Settings<br/>LAContext Touch ID"]
    DAEMON["Coffer.app --daemon<br/>Axum HTTP/1.1 + SSE over UDS<br/>Keychain · HKDF KeySet · Policy · Approvals"]
  end

  subgraph unprivileged["Zero-Keychain Domain (Native Rust & Subprocesses)"]
    CLI["coffer CLI / coffer tool / coffer run"]
    SHIM["coffer mcp-shim (optional stdio MCP)"]
    PROXY["coffer-proxy (127.0.0.1:38471)<br/>Zero-copy Anthropic / OpenAI / Gemini SSE"]
    BRIDGE["Channel Bridges (External NDJSON / SeaTalk WS)"]
    AGENTS["Local AI Agents<br/>Claude Code · Codex · Antigravity · OpenCode"]
  end

  subgraph stores["Three Local Stores (~/.coffer, debug: ~/.coffer-v2)"]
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

- **Control plane**: Dual Unix Domain Sockets inside a `0700` `~/.coffer/run/` directory — `agent.sock` (untrusted agent data plane), `group.sock` (group-turn restricted data plane), and `admin.sock` (privileged control plane), plus a compatibility `daemon.sock` symlink to `agent.sock` — all protected by same-UID `getpeereid` checks. In signed release builds (`macos-privileged` + `COFFER_TEAM_ID`), `Coffer.app` and `--daemon` perform bidirectional `LOCAL_PEERTOKEN` + `SecCodeCheckValidity` attestation against `dev.coffer.desktop` and `COFFER_TEAM_ID`, and `admin.sock` default-denies all non-`GET`/`HEAD` requests from unsigned peers. Release binaries expose zero TCP control-plane ports (`--e2e-tcp-port` compiles only under `#[cfg(feature = "e2e")]`).
- **Hardened startup**: Signed `Coffer.app --daemon` resolves the OS home directory via `getpwuid_r(getuid())` (never trusting `$HOME`) and strips untrusted proxy/CA environment variables (`HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`, `SSL_CERT_FILE`, `SSL_CERT_DIR`, `CURL_CA_BUNDLE`, `REQUESTS_CA_BUNDLE`, `NODE_EXTRA_CA_CERTS`) before spawning threads.
- **Proxy secret injection**: The daemon spawns `coffer-proxy` with an inherited anonymous `socketpair()` descriptor (`FD_CLOEXEC` cleared only for that FD in `pre_exec`) and pushes `ConfigSnapshot` frames containing decrypted provider API keys strictly in memory. `coffer-proxy` watches parent exit via macOS `kqueue` (`EVFILT_PROC` / `NOTE_EXIT`) and exits immediately when the daemon terminates or the control socket closes.
- **Presence & approvals**: Destructive tool calls, new secret destination bindings, risk policy downgrades, secret reveals, and key export/import/rotation gate on `Coffer.app` hardware presence. Approved requests mint HMAC-signed single-use `PresenceGrant` tokens (`K_grant_v2`) bound to `(approval_id, kind, target_digest, nonce, expires_at)` and atomically consumed in `runs.db`.

## 3. Crate Layering & Enforced Invariants

The Cargo workspace enforces strict unidirectional layering across 9 crates (8 in `default-members`; `coffer-desktop` is excluded from `default-members` so `make verify-fast` stays under 30 seconds without WebKit/Tauri).

```mermaid
flowchart BT
  DOMAIN["coffer-domain<br/>Pure types, crypto, BM25, policy, sync rules"]
  IPC["coffer-ipc<br/>Wire contracts (serde)"]
  APP["coffer-app<br/>Use-cases, ports, supervisor, governance"]
  SEATALK["coffer-channel-seatalk<br/>Optional SeaTalk adapter"]
  INFRA["coffer-infra<br/>OS adapters, SQLite, Git, Keychain, MCP, proxy"]
  PROXY["coffer-proxy<br/>Zero-Keychain LLM proxy binary"]
  DAEMON["coffer-daemon<br/>Axum UDS HTTP/1.1 + SSE library"]
  CLI["coffer-cli<br/>Zero-Keychain coffer CLI + mcp-shim"]
  DESKTOP["coffer-desktop<br/>Tauri 2 Coffer.app + React UI"]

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
| `crates/coffer-domain` | Pure types, `CF2\x01` AEAD & `.cfk` v2 crypto, BM25F-lite, HTTP tool rendering, risk policy, sync rules, KB/skill parsers | `#![forbid(unsafe_code)]`; `clippy.toml` bans `std::fs`, `std::net`, `std::process`, `std::env`, and wall-clock time |
| `crates/coffer-ipc` | Wire contracts shared by daemon, CLI, and desktop | Pure `serde` structs; zero Tauri/WebKit dependencies |
| `crates/coffer-app` | Use-cases, `supervisor`, channel/skill/KB/migration/secret/HTTP/MCP/tool-policy/sync-doctor/preferences rules, `ProviderProjector` ports | `clippy.toml` bans bare `tokio::spawn` and `std::thread::spawn`; zero `#[cfg(target_os)]` |
| `crates/coffer-channel-seatalk` | Optional isolated SeaTalk Open API adapter + zero-Keychain WebSocket subprocess supervisor | Behind Cargo feature `seatalk`; never leaks proprietary deps into core |
| `crates/coffer-infra` | OS/platform adapters: SQLite WAL (single writer), UDS auth, MCP stdio/HTTP transport, `git` CLI & sync engine, Keychain/`LAContext` (`macos-privileged` feature), proxy server/supervisor, launchd, channel runtime | Only non-GUI crate allowed `#[cfg(target_os)]` (enforced by `scripts/check_platform_cfg.py`) |
| `crates/coffer-proxy` | Standalone zero-Keychain `coffer-proxy` child binary | Zero Keychain entitlements; never links `Security.framework` |
| `crates/coffer-daemon` | Axum HTTP/1.1 + SSE router over UDS, single-instance flock, v1-layout guard, thin HTTP handlers | WebKit-free library; `--e2e-tcp-port` compiled only under `feature = "e2e"` |
| `crates/coffer-cli` | Zero-Keychain `coffer` CLI, `coffer tool`, `coffer run`, `coffer mcp-shim` | Zero Keychain entitlements; never links `Security.framework`; no `approve`/`reject` subcommands on macOS |
| `crates/coffer-desktop` | Tauri 2 shell (`Coffer.app`, enables `coffer-infra/macos-privileged`) + Warm Stone/Obsidian React UI | Sole holder of `keychain-access-groups` & Touch ID; excluded from `default-members` and `make verify-fast` |

### Automated Workspace Gates

- **Clippy & lints**: `[workspace.lints.clippy]` denies `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `await_holding_lock`, `await_holding_refcell_ref`, `clone_on_ref_ptr`, and `cognitive_complexity`.
- **File size cap**: `scripts/check_file_sizes.py` enforces `<= 400` lines per Rust source file.
- **Platform isolation**: `scripts/check_platform_cfg.py` forbids `cfg(target_os)` outside `coffer-infra` and `coffer-desktop`.
- **Spec & doc gates**: `scripts/check_specs.py` enforces OpenSpec structure and the 400-character Requirement cap; `scripts/check_docs.py` validates relative links, ADR indexing/structure, and removed-term blacklists.
- **License & binary gates**: `cargo deny check` (`deny.toml`) enforces MIT compatibility and blocks GPL/AGPL transitive crates; CI verifies `otool -L` on `coffer` and `coffer-proxy` never links `Security.framework`.

## 4. Three Local Stores

State defaults to `~/.coffer` in release builds and `~/.coffer-v2` in debug builds (`debug_assertions`):

| Store | Path | Synced via Git? | Contents |
|---|---|---|---|
| **Vault** | `~/.coffer/vault/` | Yes (private Git repo) | `http-tools/*.toml`, `mcp.toml`, `providers.toml`, `skills/`, `skills.toml`, `knowledge/`, `instructions/global.md`, `secrets/*.enc`, `.coffer/` sync metadata |
| **Local State** | `~/.coffer/local/` | Never (machine-local, `0600`/`0700`) | `policy/tools.sealed.json`, `policy/bindings.sealed.json`, `agents.toml`, `channels.toml`, `preferences.toml`, `experiments.toml`, `tool-envs.json`, `sync/` (`device.seed`, `device_signing_key`, `trusted.toml`, `state.toml`, `holds/`), `config-backups/`, derived `kb-index.db` |
| **Runtime DB** | `~/.coffer/runs.db` | Never (SQLite WAL) | Single-writer SQLite database (linear schema V1–V6): `audit_log`, `proxy_usage`, `remote_sessions`, `mcp_invocations`, `approvals`, `provider_health`, `channel_*`, `sync_rounds`, `sync_round_files`, `schema_migrations` |

See [docs/protocols/vault-formats.md](../protocols/vault-formats.md) for exact schemas and [docs/security/threat-model.md](../security/threat-model.md) for the complete security boundary analysis.
