# ADR-0004: Pull-Not-Push Tool Gateway, No Memory Subsystem, and No Built-In Editors

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

Naively attaching every upstream MCP server directly to every coding agent dumps dozens or hundreds of JSON tool schemas into every prompt turn, inflating context token usage and degrading tool selection accuracy. Meanwhile, previous iterations accumulated secondary features — a Memory subsystem, browser Web UI, visual HTTP form builder, built-in Markdown/SKILL.md editors, Confluence importers, dashboards, and per-agent resource matrices — that duplicated what coding agents and external editors already do better.

## Decision

1. **Pull-not-push two-hop tool gateway**: Expose upstream MCP servers and declarative `vault/http-tools/*.toml` tools on demand through a CLI-first interface (`coffer tool search <query>` + `coffer tool call --stdin [--dry-run]`). Discovery uses BM25F-lite (`crates/coffer-domain/src/bm25_tool.rs`) with CJK bigram tokenization, schema parameter indexing, exact-name boost, and bilingual developer synonyms, returning Top-3 matches by default.
2. **Thin 3-meta-tool MCP compatibility shim**: For hosts or workflows that prefer MCP over shell invocation, `coffer mcp-shim` exposes exactly three meta-tools (`coffer__search_tools`, `coffer__call_tool`, `coffer__kb_search`) backed by the same daemon gateway and policy store.
3. **No Memory subsystem**: Coffer does not build, index, or push automatic agent memory. Durable team/personal reference notes belong in explicit Markdown Knowledge collections (`vault/knowledge/`) and `vault/instructions/global.md`, pulled on demand or delivered non-invasively.
4. **No built-in editors, form builders, or dashboards**: Declarative content (`vault/http-tools/*.toml`, `SKILL.md`, `vault/knowledge/**/*.md`, `vault/instructions/global.md`) is edited in the user's external editor or authored by coding agents. `Coffer.app` provides full product configuration parity (Agents, Tools policy/reach, Skills, Secrets, Providers, Channels, Sync, Settings) without embedded `<textarea>` editors, visual HTTP form builders, KPI dashboards, price tables, or a global Scope/Reach matrix (replaced by per-tool agent reach plus global resource toggles).

## Consequences

- **Positive**: Zero forced per-turn schema token tax, high tool-search recall across English and Chinese queries, calm and compact native UI, and non-invasive plain-file ownership.
- **Negative / Trade-off**: Tool invocation via `mcp-shim` takes two hops (search then call) instead of one; users edit TOML/Markdown content in their preferred editor rather than inside `Coffer.app`.
