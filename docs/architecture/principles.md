# Principles

Coffer's lasting constitution. When a spec, a doc, or an implementation disagrees with these principles, **the principles win**.

## 1. Local-First, Always

- Your vault (`~/.coffer/vault/`), encrypted secrets, audit trail, and LLM proxy live on your machine — never on a Coffer cloud.
- No account, no mandatory telemetry, no remote control plane. Multi-machine sync uses your own private Git repository as transport, with Coffer enforcing conflict, plaintext-secret, deletion-breaker and rollback-safety policy (`coffer sync ...`).
- Coffer is single-user personal infrastructure. Features that only make sense for multi-tenant enterprise SaaS do not belong here.

## 2. Capabilities, Never Keys

- AI agents are treated as **untrusted same-user processes** subject to prompt injection.
- Agents receive scoped tool capabilities — never plaintext API keys, tokens, or master keys in config files, prompts, or tool outputs.
- Secrets (`secret://<name>`) are encrypted at rest with `XChaCha20-Poly1305` + `HKDF-SHA256` domain-separated subkeys and `ref` authenticated in AAD, injected strictly in memory at execution time.
- Privilege domains are physically split: on macOS, only the signed `Coffer.app` bundle holds Keychain access and Touch ID (`LAContext`); the `coffer` CLI, tool runner, MCP shim, and proxy carry **zero Keychain entitlements**.
- Signed builds never expose a global kill-switch for the approval boundary and never silently fall back to plaintext key files. Coffer reports its exact security tier honestly in `coffer status`.

## 3. AI-Native by Construction

- **Agents are first-class operators; humans are decision-makers.** Repetitive configuration, tool authoring, and troubleshooting are designed for coding agents (Claude Code, Codex, Antigravity, and OpenCode) to perform through declarative files (`*.toml`, `*.md`) and machine-readable CLI contracts (`--json`, structured `error_code`, `request_state`, `next_action`, `--dry-run`, `coffer doctor --json`).
- **Agent-Propose, Human-Approve.** An agent may draft a new HTTP tool, MCP server, or secret reference, but any new secret destination binding, destructive tool call, or risk policy downgrade stays `Pending` until the human explicitly approves it via Touch ID in the signed `Coffer.app`.
- **Pull, not push — zero forced token tax.** Never bloat every turn of an agent's context window with unused tool schemas or unsolicited memory dumps. Expose tools on demand (`coffer tool search / call --stdin` + optional thin MCP shim) and knowledge as a compact progressive index.
- **Explicit write safety (`request_state`).** Every tool call reports `not_sent | sent_unknown | completed`. Only explicitly read-only calls with `not_sent` may retry automatically; writes never replay blindly, and `destructive` actions require parameter-bound (`args_sha256`) human confirmation.

## 4. Non-Invasive Agent Ownership

- Coffer never replaces your coding agent and never locks you in.
- Skills are symlinked into your agents' native directories; uninstalling Coffer leaves Claude Code, Codex, Antigravity, and OpenCode working without breakage.
- Coffer does not rebuild what your agent or editor already does well (no built-in chat UI, no document converter, no Markdown editor, no cron scheduler).

## 5. Small, Sharp, and Open-Source Pure

- **Desktop + CLI parity, no Web UI.** Official releases target macOS on Apple Silicon only (no Linux or Intel builds). `Coffer.app` (native macOS Menu Bar; seven object pages `Agents · Tools · Skills · Knowledge · Secrets · Providers · Channels` plus sidebar `Sync` and footer `Settings`) and `coffer` CLI are the two first-class human surfaces with equivalent product-configuration capability.
- **Radical restraint.** Say no to dashboards, matrices, price tables, and enterprise bloat. Every module must earn its bytes.
- **100% self-contained open source.** MIT-licensed, zero proprietary build dependencies, zero private external design gates, and a fast, reproducible Rust harness anyone can verify in under 30 seconds.
