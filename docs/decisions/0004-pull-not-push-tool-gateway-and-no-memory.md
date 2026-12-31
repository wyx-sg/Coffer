# ADR-0004: Pull-Not-Push Tool Gateway, No Memory Subsystem, and No Built-In Editors

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

Naively attaching every upstream MCP server directly to every coding agent dumps dozens or hundreds of JSON tool schemas into every prompt turn, inflating context token usage and degrading tool selection accuracy. Meanwhile, previous iterations accumulated secondary features — a Memory subsystem, browser Web UI, visual HTTP form builder, built-in Markdown/SKILL.md editors, Confluence importers, dashboards, and per-agent resource matrices — that duplicated what coding agents and external editors already do better.

### Decision Drivers & Product Scope Philosophy

- **Context-window discipline**: Every token pushed unconditionally into every agent turn taxes latency, cost, and reasoning quality.
- **Deliberate subtraction (Calm Control Center)**: Axrel is infrastructure (a vault, gateway, proxy, and reconciler) — not an IDE, not a chat client, not a BI dashboard, and not a competing agent memory framework. Saying **no** to overlapping features keeps the surface sharp, auditable, and calm.
- **Plain files as the universal editing surface**: Developers already have VS Code, Cursor, Neovim, Obsidian, and coding agents to author Markdown and TOML.

## Decision

1. **Pull-not-push two-hop tool gateway**: Expose upstream MCP servers and declarative `vault/http-tools/*.toml` tools on demand through a CLI-first interface (`axrel tool search <query>` + `axrel tool call --stdin [--dry-run]`). Discovery uses BM25F-lite (`crates/axrel-domain/src/bm25_tool.rs`) with CJK bigram tokenization, schema parameter indexing, exact-name boost, and bilingual developer synonyms, returning Top-3 matches by default.
2. **Thin 3-meta-tool MCP compatibility shim**: For hosts or workflows that prefer MCP over shell invocation, `axrel mcp-shim` exposes exactly three meta-tools (`axrel__search_tools`, `axrel__call_tool`, `axrel__kb_search`) backed by the same daemon gateway and policy store.
3. **No Memory subsystem**: Axrel does not build, index, or push automatic agent memory. Durable team/personal reference notes belong in explicit Markdown Knowledge collections (`vault/knowledge/`) and `vault/instructions/global.md`, pulled on demand or delivered non-invasively.
4. **No built-in editors, form builders, or dashboards**: Declarative content (`vault/http-tools/*.toml`, `SKILL.md`, `vault/knowledge/**/*.md`, `vault/instructions/global.md`) is edited in the user's external editor or authored by coding agents. `Axrel.app` provides full product configuration parity (Agents, Tools policy/reach, Skills, Secrets, Providers, Channels, Sync, Settings) without embedded `<textarea>` editors, visual HTTP form builders, KPI dashboards, price tables, or a global Scope/Reach matrix (replaced by per-tool agent reach plus global resource toggles).

## Alternatives Considered

- **Direct push-all MCP aggregation**: Simpler 1-hop invocation when a user has only 2–3 tools, but rejected because real developer setups expose 30–100+ tools across Jira, Linear, GitHub, Slack, and internal APIs — pushing all schemas burns ~15k–40k tokens per turn (our eval shows **95.9% token savings** with pull-not-push).
- **Automatic agent Memory subsystem**: Attractive as a buzzword, but rejected because implicit background memory silently hallucinates/drifts, conflicts with each host's native memory (Claude Code / Codex), and undermines inspectable Git-synced `vault/knowledge/` documents.
- **Built-in rich Markdown/TOML editors, visual HTTP form builders, and KPI dashboards**: Rejected because an embedded editor inside a Menu Bar utility is always worse than the user's real editor, bloats the React bundle, and turns a calm control plane into a cluttered workbench.

## Consequences

- **Positive**: Zero forced per-turn schema token tax (~95.9% token savings), high tool-search recall across English and Chinese queries, calm and compact native UI, and non-invasive plain-file ownership.
- **Negative / Trade-off**: Tool invocation via `mcp-shim` takes two hops (search then call) instead of one; users edit TOML/Markdown content in their preferred external editor rather than inside `Axrel.app`.
- **Revisit Trigger**: Revisit 1-hop direct tool pinning only if a narrow allowlist of high-frequency tools demonstrably needs zero-search latency without reintroducing global schema bloat.
