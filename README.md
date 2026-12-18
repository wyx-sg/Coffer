# Coffer

<p align="center">
  <a href="./LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue"></a>
  <img alt="Platform: macOS (Apple Silicon)" src="https://img.shields.io/badge/platform-macOS%20%28Apple%20Silicon%29-555">
  <img alt="Status: v2 Rust Architecture" src="https://img.shields.io/badge/status-v2%20alpha-4353D8">
</p>

> **The local-first AI agent control plane and secret vault.** Capabilities, never keys — built in Rust for Claude Code, Codex, and Gemini. Official builds target macOS on Apple Silicon.

Coffer gives your local AI coding agents shared tools, encrypted credentials, a zero-copy LLM proxy, and shared context — while keeping plaintext secrets behind OS presence verification (macOS Touch ID) and keeping your agents completely non-invasive.

## Core Principles

Read the full constitution in [docs/architecture/principles.md](./docs/architecture/principles.md), UI/UX bar in [docs/architecture/design-principles.md](./docs/architecture/design-principles.md), and architecture spec in [docs/architecture/v2-blueprint.md](./docs/architecture/v2-blueprint.md):

1. **Local-First, Always** — No Coffer cloud, no account. Back up and migrate with your own Git repo (`coffer vault push / pull / init --from`).
2. **Capabilities, Never Keys** — `secret://<name>` credentials are encrypted with `XChaCha20-Poly1305` + `HKDF-SHA256` + AAD, injected strictly in memory, and guarded by macOS Touch ID destination binding.
3. **AI-Native by Construction** — Declarative `*.toml` / `*.md` files, Agent-Propose / Human-Approve workflow, CLI-first on-demand tools (`coffer tool search / call --stdin`), and explicit write safety (`request_state: not_sent | sent_unknown | completed`).
4. **Non-Invasive Agent Ownership** — Skills symlink cleanly into Claude Code, Codex, and Gemini. Uninstall Coffer and your agents keep working.
5. **Small, Sharp, and Open-Source Pure** — MIT licensed, native macOS Menu Bar + 6-item Desktop App + 100%-parity `coffer` CLI, zero Web UI bloat.

## Architecture (`v2`)

```mermaid
flowchart TB
  subgraph privileged["Privileged Domain (Signed Coffer.app)"]
    APP["Coffer.app<br/>Menu Bar · 6-Tab UI · LAContext Touch ID"]
    DAEMON["Coffer.app --daemon<br/>HTTP/1.1 + SSE over UDS (~/.coffer/run/daemon.sock)"]
  end

  subgraph unprivileged["Zero-Keychain Domain (Native Rust)"]
    CLI["coffer CLI / coffer tool"]
    SHIM["coffer mcp-shim (optional)"]
    PROXY["coffer-proxy (127.0.0.1:38471)<br/>Zero-copy Anthropic / OpenAI / Gemini SSE"]
  end

  subgraph storage["Three Local Stores"]
    VAULT["~/.coffer/vault/ (Git repo)<br/>http-tools · mcp · skills · knowledge · secrets"]
    LOCAL["~/.coffer/local/<br/>HMAC-sealed bindings & risk policy"]
    DB["~/.coffer/runs.db (SQLite WAL)<br/>Audit · raw token/cache telemetry · remote sessions"]
  end

  CLI -->|"UDS + LOCAL_PEERTOKEN"| DAEMON
  SHIM -.->|"UDS"| DAEMON
  APP -->|"UDS + PresenceGrant"| DAEMON
  DAEMON -->|"Anonymous socketpair()"| PROXY
  DAEMON --> VAULT
  DAEMON --> LOCAL
  DAEMON --> DB
```

## Development

> Looking for the legacy Python/FastAPI `0.2.x` release? See the frozen [`v0.x`](https://github.com/wyx-sg/Coffer/tree/v0.x) branch (`v0.x-freeze`).

```bash
# Fast verification loop (< 30s): rustfmt, clippy, unit tests, spec & boundary gates
make verify-fast

# Run the CLI (debug builds isolate state to ~/.coffer-v2)
cargo run -- status --json
```

## License

MIT — see [LICENSE](./LICENSE).
