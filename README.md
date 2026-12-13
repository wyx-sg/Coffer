# Coffer

**English** · [简体中文](./README.zh-CN.md)

<p align="center">
  <a href="https://wyx-sg.github.io/Coffer/"><img alt="Docs" src="https://img.shields.io/badge/docs-coffer-4353D8"></a>
  <a href="./LICENSE"><img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-blue"></a>
  <img alt="Platform: macOS" src="https://img.shields.io/badge/platform-macOS-555">
</p>

> A local-first vault and control plane for your AI coding agents. Configure MCP servers, custom HTTP tools, skills, plain-file knowledge & memory, and model providers once — every agent on your machine shares them.

Coffer is one resident daemon on your machine (`127.0.0.1:38470` only — no account, no vendor cloud) paired with a sibling zero-translation local model proxy (`127.0.0.1:38471`). Shared assets live as plain files inside a Git-backed vault under `~/.coffer`, while each coding agent's own configuration files stay authoritative. You manage Coffer from a Web UI, a native macOS desktop app (Tauri 2 + Touch ID), Telegram or SeaTalk channels on your phone, or the `coffer` CLI — where every operation the UI offers has a matching command, so your agents can configure Coffer too while secret plaintext stays gated behind human presence.

📖 **Documentation:** <https://wyx-sg.github.io/Coffer/> ([中文](https://wyx-sg.github.io/Coffer/zh/))

## System architecture

```mermaid
flowchart TB
  subgraph surfaces["Entry Surfaces"]
    UI["Web UI (React 18 SPA)"]
    APP["macOS Desktop App + Touch ID (Tauri 2)"]
    CLI["coffer CLI"]
    IM["Telegram / SeaTalk Channels"]
  end

  subgraph daemon["coffer-daemon (127.0.0.1:38470 — single writer)"]
    API["Loopback HTTP API (Host + Origin + Token Guard)"]
    REC["Level-Triggered Reconciler"]
    GW["Tiered MCP Gateway + BM25 Search (/mcp)"]
    TURN["Turn Orchestrator + Scheduled Tasks"]
    SEC["Secret Boundary (Fernet + Keychain)"]
    STORE[("Git Vault + SQLite runs.db")]
  end

  subgraph proxy["Local Model Proxy (127.0.0.1:38471 — sibling process)"]
    MP["Zero-Translation Byte-Tee SSE Relay (TTFT, prompt-cache tokens, API key isolation)"]
  end

  subgraph agents["Downstream Coding Agents"]
    AG["Claude Code · Codex · Cursor · OpenCode · DeepSeek Harness · Antigravity"]
  end

  UI -->|"loopback REST"| API
  CLI -->|"loopback REST"| API
  APP -->|"HMAC presence grants"| SEC
  IM -->|"outbound polling / bridge WebSocket"| TURN
  API --> REC
  API --> SEC
  API --> STORE
  GW --> STORE
  TURN --> STORE
  SEC -->|"attested in-memory keys"| MP
  MP -->|"usage spool (.jsonl)"| STORE
  REC -->|"coffer-mcp-shim, symlinked skills, projected providers, SessionStart memory hook"| AG
  TURN -->|"drives local turns & sessions"| AG
  AG -->|"coffer-mcp-shim (stdio to /mcp)"| GW
  AG -->|"per-agent local proxy token"| MP
```

## Supported coding agents

Coffer registers six coding agent types. Each product's CLI and IDE/desktop forms share one configuration directory, so one registered agent covers both. Every capability follows from per-agent descriptor facets — surfaces omit features an agent lacks rather than showing disabled controls:

| Agent | Default config dir | MCP gateway & skills | Model provider proxy | Memory (`SessionStart` hook) | Chat, channels & scheduled turns | Session listing |
| --- | --- | --- | --- | --- | --- | --- |
| **Claude Code** (`claude_code`) | `~/.claude` | ✓ | ✓ (Anthropic wire + tier pins) | ✓ (`settings.json`) | ✓ (Claude Agent SDK) | ✓ (list, resume, rename, delete) |
| **OpenAI Codex** (`codex`) | `~/.codex` | ✓ | ✓ (Responses wire + model catalog) | ✓ (`hooks.json`) | ✓ (`codex app-server` JSON-RPC) | ✓ (list, resume, rename, delete) |
| **Cursor** (`cursor`) | `~/.cursor` | ✓ | Not offered | Not yet¹ | ✓ (`cursor-agent -p`) | ✓ (`chats/*/store.db`, resume) |
| **OpenCode** (`opencode`) | `~/.config/opencode` | ✓ | ✓ (OpenAI-compatible wire) | Not yet¹ | ✓ (`opencode run`) | ✓ (`opencode.db` 1.x/2.x, resume, delete) |
| **DeepSeek Harness** (`deepseek_harness`) | `~/.dsh` | ✓ | Not yet | Not yet¹ | ✓ (`dsh --profile headless`) | ✓ (`sessions/` + `session_projcache`) |
| **Google Antigravity** (`antigravity`) | `~/.gemini/config` | ✓ | Not offered | Not offered | Terms² | Not offered |

- **Not offered**: the product exposes no documented custom model endpoint, session-start hook, or conversation store.
- **Not yet**: the product supports a mechanism that Coffer has not wired yet. ¹During Coffer-driven turns (channels and scheduled tasks), Cursor, OpenCode, and DeepSeek Harness receive project memory through the turn prompt.
- **Terms**: ²Google does not permit wrapping `agy` inside third-party tools on a personal plan; Antigravity joins Coffer at its shared `~/.gemini/config` layer only.
- All six agents also get read-only config-file previews (opened in your own editor) and direct MCP entry inspection/adoption; Claude Code and Codex include plugin toggle/uninstall, and Claude Code, Codex, and Cursor include native hook inspection. See the [Agents guide](https://wyx-sg.github.io/Coffer/guides/agents).

## Core capabilities & engineering highlights

- **Tiered MCP Gateway & Custom HTTP Tools**: Aggregates stdio upstreams, Streamable HTTP upstreams, and custom HTTP API tool groups (across `test` and `live` environments with pre-flight JSON Schema argument validation) behind one namespaced endpoint (`<server>__<tool>`), with per-session lazy subprocess isolation, per-agent `reach` allow-lists, and secret-masked invocation logs. Past the default 50-tool budget, `tools/list` serves a 90-day usage-ranked slice (reserving at least one tool per visible server) while `coffer__search_tools` indexes the full catalogue with deterministic CJK-bigram + schema-weighted BM25 — cutting Turn-1 tool-schema prompt tokens by **~81%** (`28,241 → 5,278` tokens on a 285-tool / 22-server catalogue; BM25 `recall@5` `0.51 → 0.79`) within a **`≤ 50 ms`** median gateway overhead budget while keeping every enabled, in-scope tool directly callable.
- **Zero-Translation Local Model Proxy**: Runs as an attested sibling process on `127.0.0.1:38471` that survives `coffer-daemon` restarts and upgrades without dropping live SSE model streams. Relays Anthropic Messages and OpenAI Responses traffic byte for byte without protocol translation — keeping `anthropic-beta` headers, prompt caching, and thinking signatures intact — while isolating upstream API keys in proxy memory (agents hold per-agent local proxy tokens only) and metering streaming TTFT, disjoint 5m/1h prompt-cache writes & cache reads, reasoning tokens, and cost on a side-copy spooled into `runs.db`.
- **Prompt-Injection Secret Boundary**: Treats a prompt-injected same-user coding agent with shell access as the primary adversary. Secrets live at rest solely as Fernet ciphertext (`~/.coffer/vault/secret/<ref>.enc`) under a master key kept in a Team-ID-scoped macOS Keychain access group; configs, logs, audit rows, and sync commits hold opaque refs only. No REST route, CLI command, or MCP tool ever returns secret plaintext or the master key, and binding an existing secret to any new command, URL, header slot, or `coffer run` local-process grant requires human presence in the desktop app (`LocalAuthentication` / Touch ID with zero reuse window, mutual HMAC attestation, HMAC-sealed boundary state, and zero cross-origin redirect following).
- **Plain-File Knowledge, Project Memory & Git Vault Sync**: Zero vector databases, chunking pipelines, or opaque indexes (an `import-linter` contract bans embedding libraries from the codebase). Knowledge collections are plain Markdown folders catalogued via progressive disclosure in the auto-rendered `coffer-guide` skill so agents pull files on demand with native `Read` and `Grep`. Shared project memory lives in `vault/memory/projects/<project>/`, written by the agents themselves and handed over within a **`≤ 4 KB`** budget at session start via `coffer memory session-start`. `~/.coffer/vault` is a Git repository where every write is a validated commit naming its writer, with optional pre-snapshotted three-way Git merge sync across machines you own.
- **Multi-Channel Turn Runtime & Scheduled Tasks**: Drive local coding agents from Telegram (outbound long-polling) or SeaTalk (isolated `coffer-seatalk-bridge` outbound WebSocket process carrying no Keychain entitlement) with zero inbound ports. Enforces single-use 8-character owner pairing, per-conversation FIFO turn queuing, burst coalescing, a `300 s` idle watchdog with sub-agent progress keepalives, and one-click session resume in your preferred terminal. Scheduled tasks (`PROMPT.md` on cron, interval, or one-off schedules with 7-day missed-slot catch-up) execute through the same turn orchestrator.
- **Spec-Driven Quality Gates & Safe Reconciliation**: Built under [OpenSpec](https://github.com/Fission-AI/OpenSpec) (`26` capability specs, `2,069+` acceptance-tested scenarios audited 1:1 against test markers), `140+` Architecture Decision Records (`docs/decisions/`), generated `Pydantic → OpenAPI → TypeScript` wire contracts (zero hand-written wire types), and `20` enforced `import-linter` architectural contracts across `surfaces → application → domain`. A level-triggered reconciler converges every external agent config file Coffer writes using compare-and-swap fingerprints (`CONFIG_FILE_STALE`), comment-preserving `tomlkit` edits, and timestamped backups under `~/.coffer/config-backups/`.

## Architecture & documentation

- **Overview & rationale**: [Why Coffer](https://wyx-sg.github.io/Coffer/start/why-coffer) · [Architecture overview](https://wyx-sg.github.io/Coffer/architecture/) · [Principles](https://wyx-sg.github.io/Coffer/architecture/principles) · [Decision records](https://wyx-sg.github.io/Coffer/architecture/decisions) ([`docs/decisions/`](./docs/decisions/))
- **Runtime & security**: [Daemon & processes](https://wyx-sg.github.io/Coffer/architecture/daemon) · [MCP gateway](https://wyx-sg.github.io/Coffer/architecture/mcp-gateway) · [Local model proxy](https://wyx-sg.github.io/Coffer/architecture/model-proxy) · [Security model](https://wyx-sg.github.io/Coffer/architecture/security)
- **Agents & subsystems**: [Agent facets](https://wyx-sg.github.io/Coffer/architecture/agent-facets) · [The reconciler](https://wyx-sg.github.io/Coffer/architecture/reconciler) · [Knowledge](https://wyx-sg.github.io/Coffer/architecture/knowledge) · [Memory](https://wyx-sg.github.io/Coffer/architecture/memory) · [Chat & turns](https://wyx-sg.github.io/Coffer/architecture/chat) · [Vault sync](https://wyx-sg.github.io/Coffer/architecture/vault-sync)
- **Code & contracts**: [Layering & code layout](https://wyx-sg.github.io/Coffer/architecture/layering) · [Persistence](https://wyx-sg.github.io/Coffer/architecture/persistence) · [OpenSpec product contracts (`openspec/specs/`)](./openspec/specs/)

## Install

**Requirements:** git 2.40 or later; a coding agent to connect (Claude Code, Codex, Cursor, OpenCode, DeepSeek Harness, or Antigravity). Prebuilt builds are for macOS on Apple silicon; elsewhere, install from source (Python 3.12+, Node.js 20). ripgrep is optional. See [Requirements](https://wyx-sg.github.io/Coffer/start/install#requirements).

Paste this into a coding agent that can run commands on your machine:

```text
Install Coffer on this machine by following
https://wyx-sg.github.io/Coffer/start/install — pick the install path that fits
this machine. Ask me before running anything with sudo or editing my shell
profile. When it is installed, check it with `coffer daemon status`, then tell me
which coding agents it found here. Do not handle any credentials: if a step needs
a login, tell me what to do instead.
```

Or follow the [install guide](https://wyx-sg.github.io/Coffer/start/install) yourself.

## Contributing

[`AGENTS.md`](./AGENTS.md) is the operating manual and [Contributing](https://wyx-sg.github.io/Coffer/contributing/) the guide; `make verify` is the gate a change must pass. Report security issues privately, as the [security policy](./SECURITY.md) describes.

## License

Copyright © 2026 Asen. Coffer is free software under the [GNU Affero General Public License v3.0 or later](./LICENSE): you may use, change and redistribute it, and anything you distribute or offer over a network that is built on it must be released under the same licence, with its source.
