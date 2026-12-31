<p align="center">
  <img src="./assets/brand/axrel-app-icon.svg" alt="Axrel" width="96" height="96" />
</p>

<h1 align="center">Axrel</h1>

<p align="center">
  <strong>The local-first axis for your AI agents. Capabilities, never keys.</strong>
</p>

<p align="center">
  <a href="./LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue"></a>
  <img alt="Platform: macOS (Apple Silicon)" src="https://img.shields.io/badge/platform-macOS%20%28Apple%20Silicon%29-555">
  <img alt="Status: v1.0.0 (Rust)" src="https://img.shields.io/badge/status-v1.0.0-4353D8">
</p>

> Built in Rust for **Claude Code**, **OpenAI Codex**, **Antigravity**, and **OpenCode**. Official releases target macOS on Apple Silicon (`arm64`, macOS 13.0+).

Axrel (*Axis + Relay*) gives your local AI coding agents shared tools, encrypted credentials, a zero-copy LLM proxy, shared skills, and curated knowledge — while keeping plaintext secrets behind macOS Touch ID presence verification and keeping your agents completely non-invasive.

## Core Principles

Read the full constitution in [docs/architecture/principles.md](./docs/architecture/principles.md), UI/UX bar in [docs/architecture/design-principles.md](./docs/architecture/design-principles.md), and system architecture in [docs/architecture/overview.md](./docs/architecture/overview.md):

1. **Local-First, Always** — No Axrel cloud, no account. Sync across Macs through your own private Git repository with Ed25519 commit signing, plaintext/deletion guards, and HPKE device pairing (`axrel sync`).
2. **Capabilities, Never Keys** — `secret://<name>` credentials are encrypted at rest with `XChaCha20-Poly1305` + `HKDF-SHA256` + ref-bound AAD (`CF2\x01`), injected strictly in memory, and guarded by macOS Touch ID destination binding.
3. **AI-Native by Construction** — Declarative `*.toml` / `*.md` files, Agent-Propose / Human-Approve workflow, CLI-first on-demand tools (`axrel tool search / call --stdin`), optional 3-meta-tool `axrel mcp-shim`, and explicit write safety (`request_state: not_sent | sent_unknown | completed`).
4. **Non-Invasive Agent Ownership** — Skills, `axrel-guide`, MCP gateway entries, and global instructions reconcile cleanly into Claude Code, Codex, Antigravity, and OpenCode. Unsync or uninstall Axrel and your agents keep working.
5. **Small, Sharp, and Open-Source Pure** — MIT licensed, native macOS Menu Bar + 7-object Desktop App (`Agents · Tools · Skills · Knowledge · Secrets · Providers · Channels` + `Sync` + `Settings`) + parity zero-Keychain `axrel` CLI, zero browser Web UI bloat.

## Install (macOS Apple Silicon)

```bash
# Homebrew Cask (recommended)
brew install --cask wyx-sg/tap/axrel
```

Or download the signed, notarized `Axrel_<version>_aarch64-apple-darwin.dmg` (or standalone `aarch64-apple-darwin` CLI tarball) from [GitHub Releases](https://github.com/wyx-sg/Axrel/releases). See [docs/guides/quickstart.md](./docs/guides/quickstart.md) for first-run setup.

## Architecture

```mermaid
flowchart TB
  subgraph privileged["Privileged Domain (Signed Axrel.app)"]
    APP["Axrel.app<br/>Menu Bar · 7 Object Pages + Sync + Settings · LAContext Touch ID"]
    DAEMON["Axrel.app --daemon<br/>HTTP/1.1 + SSE over UDS (~/.axrel/run/{agent,group,admin}.sock)"]
  end

  subgraph unprivileged["Zero-Keychain Domain (Native Rust)"]
    CLI["axrel CLI / axrel tool / axrel run"]
    SHIM["axrel mcp-shim (optional)"]
    PROXY["axrel-proxy (127.0.0.1:38471)<br/>Zero-copy Anthropic / OpenAI / Gemini SSE"]
  end

  subgraph storage["Three Local Stores"]
    VAULT["~/.axrel/vault/ (Git repo)<br/>http-tools · mcp.toml · providers.toml · skills · knowledge · secrets"]
    LOCAL["~/.axrel/local/<br/>HMAC-sealed policy & bindings · trusted.toml · device.seed"]
    DB["~/.axrel/runs.db (SQLite WAL)<br/>Audit · raw token/cache telemetry · approvals · channels · sync rounds"]
  end

  CLI -->|"UDS + LOCAL_PEERTOKEN"| DAEMON
  SHIM -.->|"UDS"| DAEMON
  APP -->|"UDS + PresenceGrant"| DAEMON
  DAEMON -->|"Anonymous socketpair()"| PROXY
  DAEMON --> VAULT
  DAEMON --> LOCAL
  DAEMON --> DB
```

## Documentation

Axrel documents every major architectural trade-off and behavioral contract alongside the code:

- **Guides**: [Quickstart](./docs/guides/quickstart.md) · [Multi-Machine Sync](./docs/guides/multi-machine-sync.md) · [Troubleshooting](./docs/guides/troubleshooting.md) · [v1 → v2 Cutover Runbook](./docs/operations/v1-to-v2-cutover.md)
- **Architecture & Decisions**: [Architecture Overview](./docs/architecture/overview.md) · [Principles](./docs/architecture/principles.md) · [Design Principles](./docs/architecture/design-principles.md) · [Documentation & ADR Principles](./docs/architecture/documentation-principles.md) · [ADRs 0001–0014 (`docs/decisions/`)](./docs/decisions/README.md)
- **Security**: [Security Policy](./SECURITY.md) · [Threat Model](./docs/security/threat-model.md) · [Audit Scope](./docs/security/audit-scope.md)
- **Protocols & Schemas**: [HTTP Tools Schema](./docs/protocols/http-tools-schema.md) · [Vault & Crypto Formats](./docs/protocols/vault-formats.md) · [External Channel Bridge](./docs/protocols/external-channel-bridge.md) · [Error Codes & Retry Matrix](./docs/protocols/error-codes.md)
- **Specifications & Governance**: [OpenSpec (`openspec/specs/`)](./openspec/specs/) · [Review Convergence Protocol](./docs/operations/review-convergence.md) · [Contributing](./CONTRIBUTING.md) · [Releasing](./RELEASING.md) · [Changelog](./CHANGELOG.md)

## Development

> Looking for the legacy Python/FastAPI `0.2.x` release? See the frozen [`v0.x`](https://github.com/wyx-sg/Axrel/tree/v0.x) branch (`v0.x-freeze`).

```bash
# Fast verification loop (< 30s): rustfmt, clippy, unit tests, spec/doc/size/cfg gates
make verify-fast

# Build release CLI & proxy binaries from source (add `--no-default-features` to exclude optional SeaTalk adapter)
cargo build --release -p axrel-cli -p axrel-proxy

# Run the CLI (debug builds isolate state to ~/.axrel-v2)
cargo run --bin axrel -- status --json
```

## License

MIT — see [LICENSE](./LICENSE).
