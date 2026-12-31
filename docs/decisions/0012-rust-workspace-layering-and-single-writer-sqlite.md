# ADR-0012: Rust 9-Crate Layering, Single-Writer SQLite, and Native Tauri 2 Shell

- **Status**: Accepted
- **Date**: 2027-01-01

## Context

Axrel `v0.x` began as a Python/FastAPI backend plus browser Web UI. That stack struggled with four requirements for `v1.0.0`:

1. **Physical privilege isolation on macOS**: A Python interpreter cannot cleanly separate Keychain entitlements (`Axrel.app`) from zero-Keychain sidecars (`axrel` CLI, `axrel-proxy`) or enforce compile-time `#![forbid(unsafe_code)]` and zero-dependency domain boundaries.
2. **Low latency and small footprint**: A background Menu Bar daemon + zero-copy LLM streaming proxy running all day on a developer's MacBook must consume minimal idle RSS, start instantaneously, and add sub-millisecond overhead to SSE token streams.
3. **Strict architectural discipline**: Without compile-time boundaries, business rules leak into HTTP handlers, OS `#[cfg]` sprawls across crates, and SQLite write contention causes flaky `SQLITE_BUSY` failures.
4. **Native macOS desktop craft**: A browser tab on `localhost` invites cross-origin attacks, loses window focus during Touch ID prompts, and lacks a calm Menu Bar approval surface.

## Decision

1. **9-crate strict unidirectional Cargo workspace DAG**:
   - `axrel-domain` (`#![forbid(unsafe_code)]`, banned `std::fs`/`net`/`process`/`env`/clock) → `axrel-ipc` (pure serde wire DTOs) → `axrel-app` (pure use-cases, ports, cooperative `TaskSupervisor`, banned bare `tokio::spawn`/`std::thread::spawn`) → `axrel-infra` (sole non-GUI crate allowed `#[cfg(target_os)]`, slim `default-features = false` proxy core) → leaf executables/libraries (`axrel-proxy`, `axrel-daemon`, `axrel-cli`, `axrel-desktop`, plus optional `axrel-channel-seatalk`).
   - `axrel-desktop` is excluded from Cargo `default-members` so `make verify-fast` runs fmt, clippy, spec/doc/cfg/400-line gates, and unit tests in `< 30s` without linking WebKit.
2. **Three-store separation with single-writer SQLite WAL**:
   - Declarative user-owned state lives as plain files in `~/.axrel/vault/` (Git-syncable, diffable, AI-editable).
   - Machine-local security state lives in `~/.axrel/local/` (HMAC-sealed JSON/TOML, `0600`).
   - Operational telemetry and queues (`audit_log`, `proxy_usage`, `approvals`, `channels`, `sync_rounds`) live in `~/.axrel/runs.db` behind a dedicated single-writer channel (`sqlite_writer.rs`) in WAL mode with linear V1–V6 schema migrations — eliminating lock contention and write races.
3. **Native Tauri 2 Menu Bar + 7-object desktop shell (`Axrel.app`)**:
   - Menu Bar panel is the primary daily touchpoint (live health, today's tokens/cache, Approval Inbox with Touch ID).
   - Main window destroys its `WKWebView` on close to keep idle RSS minimal and communicates with `--daemon` exclusively over UDS (`uds_bridge.rs`), never TCP.

## Alternatives Considered

- **Retain Python/FastAPI + localhost Web UI**: Rejected because packaging an isolated macOS signed app with separate zero-Keychain CLI/proxy sidecars, sub-10ms cold start, low idle memory, and native `LAContext` Touch ID is brittle in Python, and a browser Web UI conflicts with UDS-only zero-TCP security.
- **Single-crate Rust monolith**: Rejected because a single crate cannot enforce that domain crypto/policy has zero I/O or that `axrel-proxy` and `axrel-cli` never transitively link `Security.framework` or SQLite (`axrel-proxy` stays ~3.2 MiB with zero SQLite/Keychain deps).
- **Electron desktop shell**: Rejected due to ~150–300 MB baseline Chromium memory overhead for a Menu Bar utility and larger notarized DMG footprint; Tauri 2 reuses macOS `WKWebView` and compiles directly alongside the Rust daemon.
- **Store vault configs/skills/knowledge inside SQLite instead of plain files**: Rejected because plain Markdown/TOML files are Git-friendly, inspectable with standard developer tools, directly readable/editable by AI agents, and resilient to schema lock-in.

## Consequences

- **Positive**: Compile-time crate boundaries and automated gates (`make verify-fast`, `cargo-deny`, `check_file_sizes.py`, `check_platform_cfg.py`) prevent architectural decay; `axrel-proxy` is a 3.2 MiB zero-Keychain binary; zero `SQLITE_BUSY` write races.
- **Negative / Trade-off**: More upfront boilerplate for IPC DTOs and trait ports across crates; desktop UI verification requires a separate `make verify-desktop` pass outside `default-members`.
- **Revisit Trigger**: Split `axrel-infra` further (e.g., `axrel-sync`, `axrel-sqlite`) only if incremental compilation times for `make verify-fast` exceed 30 seconds or a subsystem needs an independent publishable crate boundary.
