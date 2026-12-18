# Coffer v2 Architecture & Implementation Blueprint

> **Purpose**: Self-contained architectural specification, scope boundary, security model, and honest implementation status for engineers and AI agents continuing or reviewing the Coffer `v2` (`v1.0.0`) refactor.
> **Normative Specs**: Behavioral contracts live in `openspec/specs/*/spec.md`; lasting rules live in [principles.md](./principles.md) and [design-principles.md](./design-principles.md).

## 1. Product Scope

### Explicitly Removed (Do Not Re-Introduce)
- Browser-hosted Web UI (no TCP control plane, no `index.html` token injection)
- Overview dashboard, Conversations page, Memory subsystem, Scheduled Tasks, Activity/log dashboard, standalone CLIs page, generic bulk-admin workbenches, usage charts/price tables
- Per-agent global resource matrix; replaced by per-tool agent Reach plus global resource toggles
- Planned 72-file v1 sync workbench; replaced by dedicated `/sync` page backed by Git transport + Coffer policy (design: `plans/v2-multi-machine-sync-design.md`)
- Knowledge Confluence importer/`markitdown` and built-in Markdown/SKILL.md editors → plain files + external editor/agent handoff
- Custom Tools visual form builder → declarative `vault/http-tools/*.toml` with `test | LIVE` environments
- Secret plaintext scanning UI (user decision 2026-12-18) and shell reveal; secrets are encrypted single-value entries with readable labels

### Core Pillars (What Ships in `v1.0.0`)
1. **Tools Gateway**: upstream MCP (stdio / Streamable HTTP) with tools, prompts and resources plus declarative TOML Custom HTTP Tools (`test | LIVE`), CJK BM25 two-hop discovery, `coffer tool call --stdin --dry-run`, thin `coffer mcp-shim` with agent identity, sealed per-tool enable/risk/reach policy, `policy_downgrade` approvals, and explicit `request_state` (`not_sent | sent_unknown | completed`).
2. **Secrets Boundary**: `secret://<name>` encrypted with `XChaCha20-Poly1305` + `HKDF-SHA256` + AAD; single-value secrets with optional local labels; daemon-generated canonical destination bindings (`provider:<name>@origin`, `mcp:<name>:…`, `http:<group>:<env>@origin`, `local_process`) approved via Touch ID; macOS signed bundle is sole Keychain/LAContext holder; zero-Keychain CLI/proxy/shim.
3. **Zero-Copy Local LLM Proxy**: byte-passthrough streaming on `127.0.0.1:38471` (debug 38472) with Origin rejection, strict loopback Host validation, hop-by-hop header filtering, provider health probes, hot config swap, token rotation and basic usage telemetry.
4. **Five Local Agent Hosts**: declarative manifest for Claude Code, Codex, Antigravity, Cursor, OpenCode — skill symlinks, `coffer-guide`, MCP gateway entry (with `--agent` identity), global instructions blocks, provider projection and Agent-owned skills/MCP adoption.
5. **Calm Control Center Desktop App + Parity CLI**: Menu Bar panel (health, today usage, Approval Inbox, recent 3 channel conversations) + 7 object sidebar pages (`Agents · Tools · Skills · Knowledge · Secrets · Providers · Channels`) + footer `Sync` and `Settings`; shared `EntityCard` system; keychain-free CLI with full command parity; `coffer mcp|tools|skill rm|channel show/enable/disable/set|secret show/bindings/revoke|proxy token --rotate|resume --channel`.

## 2. Crate Layering & Enforced Invariants

| Crate | Responsibility & Hard Boundary |
|---|---|
| `crates/coffer-domain` | Pure types, crypto framing, BM25, policy/render/schema logic; `#![forbid(unsafe_code)]`; `clippy.toml` bans `std::fs`, `std::net`, `std::process`, `std::env`, wall clock |
| `crates/coffer-ipc` | Pure serde wire contracts shared by daemon, CLI, desktop |
| `crates/coffer-app` | Use-cases, supervisor, ports, provider projection interfaces; `clippy.toml` bans bare `tokio::spawn` and `std::thread::spawn` |
| `crates/coffer-infra` | OS/platform adapters plus current orchestration modules (channel engine, skills/knowledge governance, migrations, secret stores, MCP clients, sync helpers); only crate allowed `#[cfg(target_os)]` (enforced by `scripts/check_platform_cfg.py`) |
| `crates/coffer-daemon` | Axum HTTP/1.1 + SSE over UDS (`~/.coffer/run/daemon.sock`, dir `0700`); single-instance flock + v1-layout guard; WebKit-free library |
| `crates/coffer-cli` | Zero-Keychain-entitlement `coffer` CLI + `coffer tool` + `coffer mcp-shim` |
| `crates/coffer-desktop` | Tauri 2 shell (`Coffer.app`) + React UI with v1 design tokens/Radix primitives; excluded from `make verify-fast` |

`coffer-infra` still carries substantial orchestration that originally targeted `coffer-app` (review M12); treat that as an honest migration backlog (move use-cases incrementally into `coffer-app` with app-layer tests), not as a completed boundary. Global `[workspace.lints.clippy]` denies `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `await_holding_lock`, `clone_on_ref_ptr`, `cognitive_complexity`; scripts enforce `<=400` lines per Rust file, spec structure/400-char requirements and platform-cfg isolation; `deny.toml` blocks GPL/AGPL dependencies.

## 3. Honest Implementation Status

### Verified on `v2`
- **Security review fixes C1–C5, M1–M11, M13**: Touch ID presence gate on approval resolve, sensitive Tauri bridge routes and reveal/key export/import (dedicated Tauri presence commands), fail-closed signed peer verification with `dev.coffer.desktop` bundle ID; canonical secret destination bindings enforced across providers, MCP stdio/HTTP and HTTP tools; keychain migration refuses overwriting existing keys; v1-compatible HTTP tool rendering/schema validation/timeouts; external approvals restricted to `external_r3`; honest local-process wording; per-tool policy usage; daemon single-instance lock + v1-layout guard; safe migration targets + symlink preservation; release sidecar/entitlements fail-closed packaging and bundled CLI check; notification dedup TTL/cap + SSE keepalive/heartbeat; presence spawn_blocking + single-flight + timeout/rate limit; upstream log rotation + separate launchd log; token-free PresenceGate dead code cleanup.
- **Backend feature set**: five-host manifest/status/sync/unsync/global instructions; provider health/projection/binding; channel engine (Telegram/SeaTalk optional/external bridge), pairing/owner gate/persistent conversations/commands/threads/coalescing/held queue/media; skill import/adopt/check/drift/history/rollback; knowledge collections/lint/four-signal search/global instructions; MCP tools/prompts/resources + per-tool policy/reach/risk approvals; secret detail/usage/revoke/reveal; channel full-config revisions + channel-scoped sessions; usage window=today; proxy token rotate; CLI parity commands listed above.
- **Desktop UI**: rebuilt on v1 design tokens/Radix/Tailwind system with 7 object pages + footer `Sync`/`Settings`, fixed-height `EntityCard` grids, page search, `⌘K` palette, English/简体中文, System/Light/Dark themes, Menu Bar panel with Approval Inbox, and Playwright E2E across routes/themes/window sizes.
- **Knowledge & Sync专项设计**: delivered reports in `plans/v2-knowledge-ui-design.md` and `plans/v2-multi-machine-sync-design.md`; Sync basic Git page + safe artifact boundaries implemented; full round engine/conflict records/plaintext block/rollback protection remain the next implementation milestone.

### Remaining Work Before `v1.0.0` GA
1. **Knowledge report gaps**: doc metadata API (collection/sources/frontmatter/aliases/mtime/lint), Preview drawer, duplicate-create 409 and trash semantics, legacy `verified:` migration, Global instructions status alignment (`synced/outdated/missing/malformed/unsupported`), Problems aggregation.
2. **Sync MVP from design**: Git transport + policy round engine (auto-commit, fetch/merge-tree, newer-wins conflicts with retained history, plaintext secret blocking including known values, mass-deletion breaker, remote rollback refusal, machine descriptors, join preview, `.cfk` key flow, sync audit, sanitized remote URLs), `/sync` conflict/history/setup subpages and `coffer sync` CLI.
3. **Layering debt M12**: move use-case orchestration from `coffer-infra`/daemon handlers toward `coffer-app`; expand app-layer tests; remove remaining dead experiment flags or wire them (M3 open decision).
4. **Release operations**: Developer ID signing/notarization and DMG verification with Apple Developer credentials, Homebrew Cask + 4-target CLI artifacts, final real v1→v2 cutover requires explicit user approval (§5.4).
