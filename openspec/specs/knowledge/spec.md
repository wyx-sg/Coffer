# Knowledge

## Requirements

### Requirement: Pure Markdown collections and frontmatter schema
Knowledge SHALL store plain Markdown collections under `vault/knowledge/<collection>/` with a `README.md` (`rules`, `entry`, `uploads`, `stale_days`, `visibility`, `allow_group_chat`) and document frontmatter (`title`, `type`, `aliases`, `sources`, `verified_at`, `applies_to`), migrating legacy `verified:` via `coffer kb migrate-legacy`.

### Requirement: Four-state verification and actionable lint diagnostics
Knowledge SHALL compute four-state verification status (`fresh`, `stale`, `unverified`, `broken`) and report lint diagnostics grouped by issue kind with source line numbers and copyable fix/tidy prompts, without embedding a Markdown editor in `Coffer.app`.

### Requirement: Create-only document writes and reversible trash
Creating a new knowledge document or collection via daemon/CLI/UI SHALL fail closed with `409` on existing targets unless overwrite is explicitly guarded, default new collections to safe metadata, and delete documents into a reversible trash supporting restore/Undo.

### Requirement: Four-signal search and group-chat privacy isolation
`coffer kb search` and `coffer__kb_search` SHALL rank documents across four signals (title/aliases, headings, body BM25, verification/freshness) via the derived local `kb-index.db`, and support simulated group-turn search reporting `excluded_collections` and `elapsed_ms`. Group turns SHALL hard-exclude private or `allow_group_chat: false` collections.

### Requirement: Restricted vault-confined image asset route
`GET /v1/knowledge/asset?path=` SHALL serve only regular, non-executable image files (`png`, `jpg`, `jpeg`, `gif`, `webp`, `svg`) inside `vault/knowledge/` up to 10 MB, rejecting path traversal, symlink escapes, executables, and unsupported file types with structured `error_code` responses.

### Requirement: Debounced external change events
The daemon SHALL watch `vault/knowledge/` for external editor modifications and emit debounced `knowledge.changed` Server-Sent Events on `/v1/events` so desktop clients refresh collection state without polling.
