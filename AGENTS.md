# AGENTS.md

Operating manual for AI coding agents working on Coffer (`v2` Rust architecture → `v1.0.0`).

## 1. Source of Truth

1. [`docs/architecture/principles.md`](./docs/architecture/principles.md) — lasting constitution (Local-First · Capabilities Never Keys · AI-Native · Non-Invasive · Small & Pure). **If anything disagrees, principles win.**
2. [`docs/architecture/design-principles.md`](./docs/architecture/design-principles.md) — Calm Control Center UI/UX bar (Menu Bar first, 6 single-word sidebar items + bottom Settings, Linear/OrbStack craft).
3. [`docs/architecture/v2-blueprint.md`](./docs/architecture/v2-blueprint.md) — complete v2 architecture spec, scope decisions, and honest remaining-work checklist for agents & reviewers.
4. `openspec/specs/<capability>/spec.md` — concise behavioral contracts (8 core specs, each Requirement `<= 400` chars).

## 2. Architecture & Crate Layering

Enforced at compile time by Cargo dependencies + `[workspace.lints.clippy]`:

| Crate | Role | Hard Boundary |
|---|---|---|
| `crates/coffer-domain` | Pure types, crypto framing, BM25, risk policy rules | `#![forbid(unsafe_code)]`; no `std::fs`, `std::net`, `std::process`, `std::env`, or wall clock |
| `crates/coffer-ipc` | Wire contracts shared by daemon, CLI, and desktop | Pure serde structs; zero Tauri/WebKit deps |
| `crates/coffer-app` | Use-cases, supervisor and provider projection ports | No bare `tokio::spawn` (use `supervisor`); no `#[cfg(target_os)]`; spawn lint currently enforced here only |
| `crates/coffer-infra` | SQLite WAL (single writer), UDS, MCP transport, `git` CLI, OS keychain/Touch ID, plus current orchestration modules (channel engine, skill/kb governance, migrations, HTTP/MCP adapters) | Only layer allowed to touch OS/platform `#[cfg(target_os)]`; orchestration migration to `coffer-app` is an explicit backlog (M12) |
| `crates/coffer-daemon` | Axum HTTP/1.1 + SSE over UDS (`~/.coffer/run/daemon.sock`, dir `0700`) | WebKit-free library so `make verify-fast` stays `< 30s` |
| `crates/coffer-cli` | Zero-Keychain-entitlement `coffer` CLI + `coffer tool` + `coffer mcp-shim` | Zero Keychain access; `approve`/`reject` forbidden on macOS Tier 1 |
| `crates/coffer-desktop` | Tauri 2 shell (`Coffer.app`), Menu Bar panel + 7 object pages (`Agents · Tools · Skills · Knowledge · Secrets · Providers · Channels`) + footer `Sync`/`Settings`, v1 design-system React UI, `LAContext` Touch ID | Excluded from Cargo `default-members` and `make verify-fast` |

## 3. Non-Negotiable Engineering Rules

- **License**: MIT (`v2` / `v1.0.0+`). `cargo-deny` (`deny.toml`) blocks GPL/AGPL transitive dependencies.
- **No AI Slop**: Zero `.unwrap()`, `.expect()`, `panic!()`, or `await_holding_lock` in production code (enforced by Clippy `deny`); keep files `<= 400` lines (`scripts/check_file_sizes.py`).
- **Security Isolation**:
  - Dev builds (`debug_assertions`) isolate state to `~/.coffer-v2` so they never collide with daily `v0.x`.
  - Signed macOS `Coffer.app` (`--daemon`) reads home via `getpwuid_r(getuid())` (never `$HOME`), strips `HTTP_PROXY`/`SSL_CERT_FILE`, and compiles `--e2e-tcp-port` only under `#[cfg(feature = "e2e")]`.
- **Git & PR Hygiene**:
  - Never push directly to `main`. Never merge an open PR without explicit user instruction.
  - Run `make verify-fast` before every commit; use Conventional Commits (`feat(scope): ...`).
  - Only update `openspec/specs/` when changing an external contract (CLI, UDS IPC, vault format, security boundary).

## 4. Common Commands

```bash
make verify-fast   # < 30s: clippy + unit tests (default-members) + spec/size/cfg gates
make verify        # full workspace + cargo-deny + integration tests
```
