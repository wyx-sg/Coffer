# Contributing to Coffer

Thank you for contributing to Coffer! Coffer is MIT-licensed, local-first, and built to stay small, sharp, and easy to read.

## Prerequisites

- **Rust** (stable, `rustup`) — required for all core crates and CLI
- **Python 3.12+** — stdlib only, used for lightweight repo lint scripts
- **Node 22 LTS** — only needed when working on the desktop UI (`crates/coffer-desktop`)

Official builds target macOS on Apple Silicon. `coffer-desktop` is excluded from Cargo `default-members` so core verification stays fast and does not pull WebKit/Tauri into the default loop.

## Quick Start

```bash
make verify-fast   # clippy + tests + spec/size/cfg checks (< 30s)
```

## Making Changes

1. Open a feature or fix branch off `v2` (or `main` after `v1.0.0` lands).
2. Keep changes focused and small (source files `<= 400` lines; zero `.unwrap()`/`.expect()`/`panic!()` in non-test Rust code).
3. If you change an external contract (CLI flags, UDS API, vault format, or security boundary), update the matching file in `openspec/specs/`.
4. Use [Conventional Commits](https://www.conventionalcommits.org/) (`feat(tools): ...`, `fix(proxy): ...`).
5. Run `make verify-fast` and open a Pull Request.
