# Contributing to Axrel

Thank you for contributing to Axrel! Axrel is MIT-licensed, local-first, and built to stay small, sharp, and easy to read.

## Prerequisites

- **Rust** (`rust-version = 1.92`, stable via `rustup`, with `rustfmt`, `clippy`, and `cargo-deny` via `cargo install cargo-deny --locked`) — required for all core crates and CLI
- **Python 3.12+** — stdlib only for repo lint scripts (`uv` for black-box conformance tests)
- **Node 22 LTS** — only needed when working on the desktop UI (`crates/axrel-desktop`)
- **Git 2.40+** — required for SSH commit signing and `merge-tree` sync tests

Official builds target **macOS on Apple Silicon (`arm64`)**. `axrel-desktop` is excluded from Cargo `default-members` so `make verify-fast` stays under 30 seconds without pulling WebKit/Tauri into the core loop.

## Crate Map & Boundaries

See [docs/architecture/overview.md](./docs/architecture/overview.md) for the full dependency graph. In short:

- `axrel-domain` — pure types, crypto, BM25F, policy, sync rules (`#![forbid(unsafe_code)]`; zero I/O, env, network, or clock).
- `axrel-ipc` — shared wire contracts (pure `serde`, zero WebKit/Tauri deps).
- `axrel-app` — pure use-cases, ports, `supervisor` (no bare `tokio::spawn`/`std::thread::spawn`, no `#[cfg(target_os)]`).
- `axrel-channel-seatalk` — optional isolated SeaTalk adapter (feature `seatalk`).
- `axrel-infra` — OS/platform adapters (SQLite WAL, UDS, Git, Keychain/`LAContext`, MCP, proxy, launchd, channel loops).
- `axrel-proxy` — standalone zero-Keychain proxy binary (never links `Security.framework`).
- `axrel-daemon` — WebKit-free Axum UDS server library.
- `axrel-cli` — zero-Keychain `axrel` CLI + `axrel mcp-shim` (never links `Security.framework`).
- `axrel-desktop` — Tauri 2 `Axrel.app` + React UI (sole Keychain/Touch ID holder).

## Local Verification Matrix

| Command | Scope | When to Run |
|---|---|---|
| `make verify-fast` | `cargo fmt --check`, `cargo clippy --all-targets -D warnings`, `check_specs.py`, `check_docs.py`, `check_platform_cfg.py`, `check_file_sizes.py`, `check_harness_hygiene.py`, unit tests (`default-members`) | **Before every commit** (`< 30s`) |
| `make verify` | `verify-fast` + `cargo deny check` (MIT license & advisory gate) | When adding/updating Cargo dependencies |
| `python3 scripts/check_i18n.py` | English / 简体中文 UI localization coverage | When changing desktop UI strings |
| `scripts/check-release-ops.sh` | Offline release-script syntax & dry-run smoke check | When editing `scripts/` or `packaging/` |
| `make conformance-v2` | Black-box pytest conformance suite (`conformance/`) | When changing CLI, UDS API, sync, KB, or security flows |
| `make verify-desktop` | Build sidecars, UI bundle, desktop clippy/tests/build | When changing `crates/axrel-desktop/` |
| `make verify-e2e` | Playwright desktop E2E across routes, themes, and locales | Before merging major desktop UI changes |

## Making Changes

1. Open a feature or fix branch off `v2` (never push directly to `main`).
2. Keep changes focused and small: Rust source files `<= 400` lines (`scripts/check_file_sizes.py`); zero `.unwrap()`, `.expect()`, `panic!()`, `indexing_slicing`, or `await_holding_lock` in non-test Rust code.
3. **When to update OpenSpec (`openspec/specs/`)**: Update the relevant spec whenever you change an external contract (CLI flags/output, UDS HTTP API, vault/config file format, or security boundary). Keep every Requirement `<= 400` characters (`python3 scripts/check_specs.py`).
4. **When to add an ADR (`docs/decisions/`)**: Add a numbered ADR and update [`docs/decisions/README.md`](./docs/decisions/README.md) whenever you change a security trust boundary, cryptographic primitive, sync/storage contract, or major product/platform scope decision.
5. Use [Conventional Commits](https://www.conventionalcommits.org/) (`feat(tools): ...`, `fix(proxy): ...`, `docs(adr): ...`).
6. Enable the local pre-commit hook once with `make install-hooks` (`git config core.hooksPath .githooks`), run `make verify-fast` (plus any relevant checks from the matrix above), and open a Pull Request.
