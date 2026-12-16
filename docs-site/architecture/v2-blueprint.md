# Coffer v2 Architecture & Implementation Blueprint

> **Purpose**: Self-contained architectural specification, scope boundary, security model, and honest implementation status for engineers and AI agents continuing or reviewing the Coffer `v2` (`v1.0.0`) refactor.
> **Normative Specs**: Behavioral contracts live in `openspec/specs/*/spec.md` (8 specs, 29 requirements, each `<= 400` chars). Lasting rules live in [principles.md](./principles.md) and [design-principles.md](./design-principles.md).

## 1. Product Scope (14-Feature Audit Outcome)

### Explicitly Removed (Do Not Re-Introduce)
- Browser-hosted Web UI (no TCP control plane, no `index.html` token injection)
- Memory subsystem (`Pull, not push` has zero exceptions)
- Multi-machine real-time sync (`round_engine`, ORT three-way merge, 72-file sync UI) → replaced by `coffer vault push / pull / init --from <git-url>`
- Per-agent Scope / Reach matrix → replaced by a single global `enabled: bool`
- Activity / log dashboard UI → replaced by SQLite audit table + `coffer log`
- Overview KPI dashboard & Attention banners → replaced by macOS Menu Bar + `coffer status`
- Full 6-agent disk session indexer → replaced by `remote_sessions` table + `coffer resume`
- Usage charts & currency price tables → replaced by raw token / cache / TTFT telemetry + `coffer usage`
- Scheduled cron tasks
- Knowledge Confluence importer, `markitdown`, and built-in Markdown editor → replaced by plain `~/.coffer/vault/knowledge/*.md` + `coffer-guide` TOC
- Custom Tools visual form builder → replaced by declarative `~/.coffer/vault/http-tools/*.toml` with `[env.test]` / `[env.live]`
- Proprietary SeaTalk integration in the open-source core → replaced by generic `ExternalChannelBridge` stdin/stdout NDJSON plugin protocol
- Standalone `AgentsPage` and `CLIsPage` → folded into `Settings` for **Claude Code, Codex, and Gemini**

### Core Pillars (What Ships in `v1.0.0`)
1. **Tools Gateway**: Upstream MCP (stdio / Streamable HTTP) + Declarative TOML Custom HTTP Tools (`test | LIVE`), CJK BM25 two-hop discovery (`coffer tool search` returns Top-3 + schemas), `coffer tool call --stdin --dry-run`, thin optional `coffer mcp-shim`, HMAC-sealed fail-closed risk policy (`read` / `write` / `destructive`), and explicit `request_state` (`not_sent | sent_unknown | completed`).
2. **Secrets Boundary**: `secret://<name>` encrypted with `XChaCha20-Poly1305` + `HKDF-SHA256` (`K_secret_v2`, `K_grant_v2`, `K_seal_v2`) + AAD `"CF2\x01" || u32_be(len(ref)) || ref_bytes`. Physical privilege split on macOS (`Coffer.app` sole holder of `keychain-access-groups` & `LAContext` Touch ID; `coffer` CLI / `mcp-shim` / `coffer-proxy` carry zero Keychain entitlements).
3. **Zero-Copy Local LLM Proxy**: Byte-passthrough HTTP/1.1 + SSE streaming on `127.0.0.1:38471` for Anthropic, OpenAI, and Gemini with unconditional `Origin` rejection, loopback `Host` check, and sideband SSE token/cache/TTFT parsing.
4. **Shared Context & Git Backup**: Non-invasive skill symlinking for Claude Code, Codex, and Gemini + generated `coffer-guide` skill + `coffer vault push / pull / init --from`.
5. **Calm Control Center Desktop App + 100%-Parity CLI**: Menu Bar popover (live health, Touch ID Approval Inbox, recent remote sessions) + 6 single-word sidebar tabs (`Tools`, `Skills`, `Knowledge`, `Secrets`, `Providers`, `Channels`) + bottom-pinned `Settings` + `⌘K` palette.

## 2. Crate Layering & Enforced Invariants

| Crate | Hard Boundary |
|---|---|
| `crates/coffer-domain` | `#![forbid(unsafe_code)]`; `clippy.toml` bans `std::fs`, `std::net`, `std::process`, `std::env`, wall clock |
| `crates/coffer-ipc` | Pure serde wire contracts shared by daemon, CLI, desktop |
| `crates/coffer-app` | Use-cases; `clippy.toml` bans bare `tokio::spawn` and `std::thread::spawn` |
| `crates/coffer-infra` | Only core crate allowed `#[cfg(target_os)]` (enforced by `scripts/check_platform_cfg.py`) |
| `crates/coffer-daemon` | Axum HTTP/1.1 over UDS (`~/.coffer/run/daemon.sock`, dir `0700`); WebKit-free in `default-members` |
| `crates/coffer-cli` | Zero-Keychain-entitlement `coffer` CLI + `coffer tool` + `coffer mcp-shim` |
| `crates/coffer-desktop` | Excluded from Cargo `default-members` & `make verify-fast`; Tauri 2 shell + React UI |

Global `[workspace.lints.clippy]` denies `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `await_holding_lock`, `clone_on_ref_ptr`, `cognitive_complexity`. `scripts/check_file_sizes.py` enforces `<= 400` lines per `.rs` file. `deny.toml` blocks GPL/AGPL transitive dependencies.

## 3. Honest Implementation Status & Remaining Work for Future Agents

### Completed & Verified on `v2`
- MIT constitution, design principles, English-only docs, 8 OpenSpec contracts, Rust workspace & CI (`make verify-fast` `< 2s` incremental, 30 unit + async integration tests).
- `XChaCha20-Poly1305` + `HKDF-SHA256` + `CF2\x01` AAD + HMAC-sealed `PolicyStore` + `PresenceGrant` signing/verification.
- Single-writer SQLite WAL (`runs.db`: `audit_log`, `proxy_usage`, `remote_sessions`).
- HTTP/1.1-over-UDS Daemon + dev loopback bridge (`--dev-http`, `debug_assertions` only) + live Approval Inbox (`/v1/approvals`).
- Declarative TOML multi-env Custom HTTP tools (`GET /v1/tools`, `POST /v1/tools/group`, `POST /v1/tools/search`, `POST /v1/tools/call`, `POST /v1/tools/{group}/env`) + CJK BM25 + `--dry-run` redaction + `request_state`.
- Lightweight stdio MCP transport & `McpSessionPool` (`crates/coffer-infra/src/mcp_client.rs`, `mcp_config.rs`) + thin `coffer mcp-shim`.
- Zero-copy streaming proxy (`crates/coffer-infra/src/proxy.rs`) + Anthropic/OpenAI/Gemini sideband SSE token/cache parser (`sse_usage.rs`) + `providers.toml` loader.
- Non-invasive reconciler for Claude Code / Codex / Gemini + `coffer-guide` generator + `git` CLI vault backup + Telegram client / `ExternalChannelBridge` NDJSON runner / `agent_runner`.
- Black-box Rust `evals/rust_v2_eval.py` (285 tools / 89 queries, `p50 ~16ms`, `98.7%` 5-turn cost savings vs Full MCP).
- Live-wired Calm Control Center React UI (`crates/coffer-desktop/ui`) connected to real daemon endpoints.

### Remaining Work Before `v1.0.0` GA (Reviewer & Next-Agent Checklist)
1. **macOS Hardware Security Integration**: Replace dev ephemeral key in `coffer-daemon` with real `Security.framework` Keychain access inside signed `Coffer.app --daemon`, wire `LAContext` Touch ID dialog into `/v1/approvals/{id}/resolve`, and implement `LOCAL_PEERTOKEN` + `SecCodeCheckValidity` client-to-daemon attestation on macOS signed builds.
2. **Unified MCP + HTTP Catalog**: Wire `McpSessionPool` tool discovery & invocation directly into `/v1/tools`, `/v1/tools/search`, and `/v1/tools/call` alongside Custom HTTP TOML tools, and tune BM25 `Recall@3` from `69.7%` toward `>= 85%`.
3. **Daemon-Managed `coffer-proxy` Subprocess**: Spawn zero-entitlement `coffer-proxy` from `coffer-daemon` with anonymous `socketpair()` key push + `kqueue EVFILT_PROC NOTE_EXIT` / `PR_SET_PDEATHSIG` auto-exit.
4. **Native Tauri 2 Shell & Flagship UI Craft Polish**: Wire Tauri 2 Rust crate (`tauri` dependency, macOS Menu Bar tray icon, native window management, UDS proxy commands) into `crates/coffer-desktop/src-tauri/`, elevate all 6 pages + Menu Bar to Apple Design Award / Raycast / Linear visual craft (dedicated SVG brand avatars for Claude Code / Codex / Gemini / Anthropic / OpenAI / Telegram / tool groups, glassmorphic vibrancy, spring-eased micro-animations, tactile Touch ID card effects, and rich crafted cards — never bare wireframe wrappers), and add Playwright E2E tests against `--e2e-tcp-port`.
5. **Stage 4 Release (Requires Apple Developer Account)**: Developer ID signing + notarization (`Coffer.app` / `.dmg`), `brew install --cask coffer` + 4-target native CLI binaries, and switching `main` to `v2` for `v1.0.0`.
