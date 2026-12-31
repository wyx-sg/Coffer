# AGENTS.md

Operating manual for AI coding agents working on Axrel (`v2` Rust architecture → `v1.0.0`).

## 1. Source of Truth

1. [`docs/architecture/principles.md`](./docs/architecture/principles.md) — lasting constitution (Local-First · Capabilities Never Keys · AI-Native · Non-Invasive · Small & Pure). **If anything disagrees, principles win.**
2. [`docs/architecture/design-principles.md`](./docs/architecture/design-principles.md) — Calm Control Center UI/UX bar (Menu Bar first, 7 single-word sidebar object pages + `Sync` + bottom `Settings`, Linear/OrbStack craft).
3. [`docs/architecture/overview.md`](./docs/architecture/overview.md) — permanent system architecture, runtime topology, crate dependency DAG, and enforced workspace invariants.
4. [`docs/decisions/README.md`](./docs/decisions/README.md) — numbered Architecture Decision Records (ADRs 0001–0014, each documenting `Context`, `Decision`, `Alternatives Considered`, and `Consequences`, governed by [`docs/architecture/documentation-principles.md`](./docs/architecture/documentation-principles.md)).
5. `openspec/specs/<capability>/spec.md` — concise behavioral contracts (**10 core specs**, each Requirement `<= 400` chars, enforced by `scripts/check_specs.py`).

## 2. Architecture & Crate Layering

Enforced at compile time by Cargo dependencies + `[workspace.lints.clippy]`:

| Crate | Role | Hard Boundary |
|---|---|---|
| `crates/axrel-domain` | Pure types, `CF2\x01`/`.cfk` crypto framing, BM25F, HTTP rendering, risk policy, sync rules, KB/skill parsers | `#![forbid(unsafe_code)]`; no `std::fs`, `std::net`, `std::process`, `std::env`, or wall clock |
| `crates/axrel-ipc` | Wire contracts shared by daemon, CLI, and desktop | Pure serde structs; zero Tauri/WebKit deps |
| `crates/axrel-app` | Pure use-cases, `supervisor`, ports, channel/skill/KB/migration/secret/HTTP/MCP/policy/sync-doctor/preferences rules, `ProviderProjector` | No bare `tokio::spawn` or `std::thread::spawn` (use `supervisor`); no `#[cfg(target_os)]` |
| `crates/axrel-channel-seatalk` | Optional isolated SeaTalk Open API adapter + zero-Keychain WS subprocess supervisor | Behind Cargo feature `seatalk`; never leaks proprietary deps into core |
| `crates/axrel-infra` | SQLite WAL (single writer), UDS auth, MCP transport, `git` CLI & sync engine, OS Keychain/Touch ID (`macos-privileged`), proxy server/supervisor, launchd, channel runtime loops | Only non-GUI crate allowed `#[cfg(target_os)]` (`scripts/check_platform_cfg.py`); pure policy/use-cases live in `axrel-app` |
| `crates/axrel-proxy` | Standalone zero-Keychain `axrel-proxy` child binary (`socketpair()` + `kqueue`) | Zero Keychain entitlements; never links `Security.framework` |
| `crates/axrel-daemon` | Axum HTTP/1.1 + SSE over UDS (`~/.axrel/run/{agent,group,admin}.sock`, dir `0700`), thin HTTP/DTO wrappers | WebKit-free library so `make verify-fast` stays `< 30s` |
| `crates/axrel-cli` | Zero-Keychain-entitlement `axrel` CLI + `axrel tool` + `axrel run` + `axrel mcp-shim` | Zero Keychain access; never links `Security.framework`; `approve`/`reject` forbidden on macOS Tier 1 |
| `crates/axrel-desktop` | Tauri 2 shell (`Axrel.app`), Menu Bar panel + 7 object pages (`Agents · Tools · Skills · Knowledge · Secrets · Providers · Channels`) + `Sync` + footer `Settings`, React UI, `LAContext` Touch ID | Excluded from Cargo `default-members` and `make verify-fast` |

## 3. Non-Negotiable Engineering Rules

- **License**: MIT (`v2` / `v1.0.0+`). `cargo-deny` (`deny.toml`) blocks GPL/AGPL transitive dependencies.
- **No AI Slop**: Zero `.unwrap()`, `.expect()`, `panic!()`, `indexing_slicing`, or `await_holding_lock` in production code (enforced by Clippy `deny`); keep Rust files `<= 400` lines (`scripts/check_file_sizes.py`).
- **Security Isolation**:
  - Dev builds (`debug_assertions`) isolate state to `~/.axrel-v2` so they never collide with daily `v0.x`.
  - Signed macOS `Axrel.app` (`--daemon`) reads home via `getpwuid_r(getuid())` (never `$HOME`), strips `HTTP_PROXY`/`SSL_CERT_FILE`, and compiles `--e2e-tcp-port` only under `#[cfg(feature = "e2e")]`.
- **Git, ADR & Spec Hygiene**:
  - Never push directly to `main`. Never merge an open PR without explicit user instruction.
  - Run `make verify-fast` before every commit (runs `rustfmt`, `clippy`, `check_specs.py`, `check_docs.py`, `check_platform_cfg.py`, `check_file_sizes.py`, and unit tests); use Conventional Commits (`feat(scope): ...`).
  - Update `openspec/specs/` when changing an external contract (CLI, UDS IPC, vault format, security boundary) and add a numbered ADR in `docs/decisions/` for lasting architectural/security/scope decisions.
  - Multi-round review/fix loops must follow [`docs/operations/review-convergence.md`](./docs/operations/review-convergence.md) (shrinking scope funnel, objective `S1–S4` stopping rules, and oscillation circuit breaker).

## 4. Common Commands

```bash
make verify-fast   # < 30s: fmt + clippy + spec/doc/cfg/size gates + unit tests (default-members)
make verify        # verify-fast + cargo-deny license/advisory gate
make verify-desktop # desktop Rust + UI production build
make conformance-v2 # black-box pytest conformance suite
```
