# Contributing to Coffer

Thank you for contributing to Coffer! Coffer is MIT-licensed, local-first, and built to stay small, sharp, and easy to read.

## Prerequisites

- **Rust** (stable, `rustup`) — required for all core crates and CLI
- **Python 3.12+** — stdlib only, used for lightweight repo lint scripts
- **Node 22 LTS** — only needed when working on the desktop UI (`crates/coffer-desktop`)

Linux contributors working on the CLI, daemon, proxy, or gateway **do not** need WebKit or Tauri system packages: `coffer-desktop` is excluded from Cargo `default-members`.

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

> **Docs note**: English documentation updates are enough for PRs — you do not need to translate Chinese docs (`docs-site/zh/`) to get a PR merged.
