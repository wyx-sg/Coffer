# Changelog

All notable changes to Axrel (`v2` Rust architecture → `v1.0.0+`) are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html). For legacy Python `v0.x` releases, see the frozen `v0.x` branch (`v0.x-freeze`).

## [Unreleased]

### Added
- **CLI Ergonomics & Diagnostics**: Added `axrel doctor --fix`, redacted `axrel support-bundle`, shell `completions` (`zsh`/`bash`/`fish`), `NO_COLOR`-aware output, semantic exit codes (`0/1/2/3/4`), per-RPC `trace_id` propagation in `axrel mcp-shim`, and `group.sock` untrusted group-chat isolation.
- **Supply-Chain & Release Hardening**: Added deterministic `SOURCE_DATE_EPOCH` CycloneDX 1.5 SBOMs, 40-char commit SHA-pinned GitHub Actions, SLSA build provenance attestation + post-release verification, and release binary size ceilings (`axrel-proxy` slimmed to ~3.2 MiB).

### Security
- **Second-Order Hardening**: Sealed approval deduplication (`business_key`), fail-closed `approvals.sealed.json` & `trusted.mac` (including HMAC-sealed peer `pairing_pubkey`), post-rotation `.prev.<fp>` Keychain backup cleanup, `CS_DEBUGGED` peer rejection in `axrel_macos.m`, strict `.git/config` allowlist across `sync` and `vault_git`, per-route DNS SSRF & traversal protection in `axrel-proxy`, and JSON-escaped `StreamMasker` patterns.

### Changed
- **Brand Upgrade (`Coffer` → `Axrel`)**: Renamed the product, macOS app (`Axrel.app`, `dev.axrel.desktop`), workspace crates (`axrel-*`), binaries (`axrel`, `axrel-proxy`), state directory (`~/.axrel`, debug `~/.axrel-v2`), and specs/docs from Coffer to **Axrel** (*Axis + Relay — The local-first axis for your AI agents. Capabilities, never keys.*). See [docs/operations/migrating-from-coffer.md](./docs/operations/migrating-from-coffer.md) for upgrading from legacy `~/.coffer`.
- **Flagship X1 Icon Pipeline & Calm Control Center Polish**: Added canonical X1 (Sculpted Relay Blades) SVG sources (`assets/brand/`), reproducible `scripts/build-icons.sh` generating `icon.icns` + 1024px `icon.png` + `@2x` macOS Menu Bar template icons, route-level React code-splitting (main UI bundle 739 kB → 101 kB), full presence-IPC error localization, and refined Menu Bar + desktop control center surfaces.

### Documentation
- Replaced transitional `v2-blueprint.md` with permanent [Architecture Overview](./docs/architecture/overview.md) and Mermaid runtime/crate diagrams.
- Established numbered MADR Architecture Decision Records (`ADR-0001` through `ADR-0009`) under [`docs/decisions/`](./docs/decisions/README.md).
- Resolved OpenSpec conflicts (`channels` vs `secret-boundary`, `agent-reconciler` vs `tool-gateway`), split out [`openspec/specs/knowledge/spec.md`](./openspec/specs/knowledge/spec.md), and added P2 sync security contracts to [`openspec/specs/vault-sync/spec.md`](./openspec/specs/vault-sync/spec.md).
- Added [Threat Model](./docs/security/threat-model.md), [HTTP Tools Schema](./docs/protocols/http-tools-schema.md), [Vault & Crypto Formats](./docs/protocols/vault-formats.md), [External Channel Bridge](./docs/protocols/external-channel-bridge.md), [Error Codes & Retry Matrix](./docs/protocols/error-codes.md), and user guides (`quickstart`, `multi-machine-sync`, `troubleshooting`).
- Added automated `scripts/check_docs.py` drift gate wired into `make lint` / `make verify-fast`.

## [1.0.0-alpha.1] - 2026-12-18

### Added
- **Clean-slate MIT-licensed Rust workspace** (`coffer-domain`, `coffer-ipc`, `coffer-app`, `coffer-channel-seatalk`, `coffer-infra`, `coffer-proxy`, `coffer-daemon`, `coffer-cli`, `coffer-desktop`) targeting macOS on Apple Silicon (`arm64`, macOS 13.0+).
- **Secret Boundary & Privilege Split**: `CF2\x01` `XChaCha20-Poly1305` + `HKDF-SHA256` subkey hierarchy, HMAC-sealed local risk policy & canonical destination bindings, single-use `PresenceGrant` Touch ID approvals in signed `Coffer.app`, zero-Keychain `coffer`/`coffer-proxy`/`coffer mcp-shim` binaries, `coffer run` masked child execution, and `.cfk` v2 Argon2id master-key backups.
- **Tool Gateway**: Unified upstream MCP (stdio / Streamable-HTTP, tools/prompts/resources, stateful session leases) and declarative `vault/http-tools/*.toml` (`test`/`live` envs) gateway with CJK BM25F-lite discovery, `--dry-run` redaction, per-tool enable/risk/reach policy, anti-rug-pull baseline tracking, explicit `request_state`, and 3-meta-tool `coffer mcp-shim`.
- **Zero-Copy Local LLM Proxy (`coffer-proxy`)**: Loopback byte-passthrough streaming proxy (`127.0.0.1:38471`) for Anthropic, OpenAI, and Gemini with anonymous `socketpair()` key injection, `kqueue` parent-death watch, strict `Host`/`Origin` isolation, token-free health probes, and task-tagged raw token/cache/TTFT telemetry.
- **Four Local Agent Hosts**: Declarative reconciler and non-invasive provider projection for Claude Code, OpenAI Codex, Antigravity, and OpenCode (`coffer agents sync|status|unsync`, `coffer provider project|deproject`, skill import/adopt/rollback, `vault/instructions/global.md` markers).
- **Knowledge Subsystem**: Pure Markdown collections with frontmatter verification, grouped lint diagnostics, create-only writes, reversible trash/restore, four-signal local search with group-chat privacy isolation, vault-confined image asset route, and debounced `knowledge.changed` SSE events.
- **Multi-Machine Vault Sync (`coffer sync`)**: Single private Git repo per `vault_id` with Ed25519 SSH commit signing, `trusted.toml` verification (`unverified_changes`), X25519/HPKE 6-digit SAS device pairing, `merge-tree` newer-wins conflict records (`--undo`), `toml_edit` structured three-way TOML merges, pre-commit plaintext scanning, deletion circuit breakers, and local-only `.git/info/exclude` boundaries.
- **Channels**: Native Telegram outbound polling, optional isolated SeaTalk adapter, generic zero-Keychain NDJSON `ExternalChannelBridge`, persistent thread-bound sessions with `coffer resume`, owner pairing, burst coalescing, and strict local presence isolation.
- **Calm Control Center Desktop App & Ops**: Tauri 2 Menu Bar panel + 7 object pages + `Sync` + `Settings`, English/简体中文 localization, Warm Stone/Obsidian themes, `⌘K` command palette, `runs.db` V1–V6 versioned SQLite migrations with `VACUUM INTO` snapshots, `coffer log --daemon/--mcp/--trace`, `coffer migrate from-v1`, signed Tauri updater & Homebrew Cask release pipeline.
