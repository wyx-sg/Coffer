# ADR-0013: Non-Invasive Agent Reconciliation and In-Process BM25F-Lite Discovery

- **Status**: Accepted
- **Date**: 2027-01-01

## Context

Developers switch daily across multiple local AI coding agents (**Claude Code**, **OpenAI Codex**, **Antigravity**, and **OpenCode**). Each host stores skills, MCP server registrations, provider endpoints, and global instructions in different config formats and paths. Simultaneously, agents need fast, accurate discovery over dozens of HTTP/MCP tools and hundreds of bilingual (English + Chinese) Knowledge Markdown documents without blowing up their context window or requiring cloud embedding APIs.

## Decision

1. **Declarative host manifests + non-invasive reconciliation (`crates/axrel-infra/src/agent_manifest.rs`)**:
   - One declarative manifest per host defines config paths, skill directories, MCP injection format (JSON/TOML), global instruction path, and provider projection targets.
   - **Skills**: Enabled vault skills and `axrel-guide` are symlinked into each host's skills directory; user-authored unmanaged skills are never deleted (and can be adopted explicitly).
   - **Global instructions (`global.md`)**: Injected strictly between byte-preserving `<!-- AXREL:GLOBAL:START -->` / `<!-- AXREL:GLOBAL:END -->` markers so all existing user text in `CLAUDE.md` / `AGENTS.md` / `GEMINI.md` is untouched.
   - **Reversible provider projection (`ProviderProjector`)**: Original host config files are backed up under `local/config-backups/` before pointing base URLs to `axrel-proxy`, and `unsync` / `uninstall` cleanly restores originals so every host continues working independently without Axrel.
2. **In-process two-hop BM25F-lite search with CJK bigrams (`crates/axrel-domain/src/bm25.rs`)**:
   - Both `axrel tool search` and Knowledge search run an in-process, deterministic, zero-network BM25F-lite ranker with weighted fields (name/title, aliases, description, schema parameters, group/collection), CJK character bigram tokenization, and bilingual synonym expansion.
   - Measured offline on `evals/rust_v2_eval.py`: **Recall@3 = 91.0%**, **CJK Recall@3 = 97.1%**, **p50 latency ~5.8 ms**, and **95.9% token savings** versus dumping full tool schemas into context.

## Alternatives Considered

- **Wrapper CLI / shell hijacking (e.g., shadowing `claude` / `codex` binaries on `PATH`)**: Rejected because wrapping host CLIs breaks IDE extensions, native updates, and user muscle memory, and violates Principle #4 (Non-Invasive Agent Ownership).
- **Overwriting host configuration files outright**: Rejected because developers maintain custom MCP servers, personal rules, and provider overrides in host configs; destructive overwrites cause data loss and break trust on uninstall.
- **Embedding models + vector database (`sqlite-vec`, Qdrant, or remote OpenAI/Gemini embeddings) for tool & KB search**: Rejected for `v1.0.0` because remote embeddings violate Local-First (sending private vault docs/tool schemas to external APIs and failing offline), while local ONNX/GGUF embedding runtimes add hundreds of megabytes to the app bundle and seconds of cold-start latency. Deterministic BM25F-lite + CJK bigrams already exceeds 90% Recall@3 at ~6 ms with zero external dependencies.
- **Push all MCP tools eagerly into every agent session**: Rejected because exposing 50+ schemas consumes tens of thousands of tokens per turn and degrades tool selection accuracy (see also [ADR-0004](./0004-pull-not-push-tool-gateway-and-no-memory.md)).

## Consequences

- **Positive**: Installing, unsyncing, or uninstalling Axrel leaves all four coding agents intact; tool and knowledge search works 100% offline in milliseconds with high bilingual accuracy and zero model downloads.
- **Negative / Trade-off**: Pure lexical/bigram BM25F-lite with curated synonyms can miss purely conceptual paraphrases that share no stems or synonyms.
- **Revisit Trigger**: Layer optional local semantic re-ranking on top of BM25F-lite only if Apple's OS-provided on-device embeddings (zero bundle bloat, zero cloud calls) become universally available on supported macOS versions and measurably improve eval Recall@3 beyond 95%.
