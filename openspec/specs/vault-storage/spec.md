# Vault Storage

## Requirements

### Requirement: Three-store local layout
Coffer SHALL use `~/.coffer/vault/` Git repo (`http-tools/`, `mcp.toml`, `skills/`, `knowledge/`, `instructions/global.md`, `secrets/*.enc`), `~/.coffer/local/` (policy/bindings, `agents.toml`, `config-backups/`, derived `kb-index.db`, local-only sync excludes, migrated `backup/work.sql`), and `~/.coffer/runs.db` single-writer SQLite WAL (audit, usage, sessions, channels, approvals, sync rounds).

### Requirement: Multi-machine sync via Git transport and Coffer policy
Coffer SHALL sync `vault/` between machines via a private Git repo with Coffer-owned safety: local commits, fetch/merge-tree, newer-wins whole-file conflict records without blocking, plaintext/deletion holds, rollback refusal, format/vault-id checks, join preview with backup, and machine descriptors. Argon2id `.cfk` backups carry the vault key out-of-band.

### Requirement: Dev isolation and one-off v1 migration
Debug builds (`debug_assertions`) SHALL default to `~/.coffer-v2` to avoid colliding with an active `v0.x` installation. Legacy `v0.x` Fernet secrets SHALL be migrated via explicit offline `coffer migrate from-v1` (signed `Coffer.app` for Keychain mode) rather than permanent dual-read runtime crypto.

### Requirement: Knowledge collection rules and four-signal search
Knowledge SHALL use pure Markdown collections with README (`rules`/`entry`/`uploads`/`stale_days`/`visibility`/`allow_group_chat`) and frontmatter (`title`/`type`/`aliases`/`sources`/`verified_at`/`applies_to`; legacy `verified` migrated), four-state verification, lint lines/groups/prompts, create-only writes, trash restore, and four-signal search with group-privacy simulation.

### Requirement: Knowledge image assets and change events
`GET /v1/knowledge/asset?path=` SHALL serve only regular, non-executable image files (png/jpg/jpeg/gif/webp/svg) inside `vault/knowledge`, up to 10 MB, rejecting traversal, symlink escapes, executables and other files with structured `error_code` responses. `/v1/events` SHALL emit debounced `knowledge.changed` SSE events for external `knowledge/` changes.

### Requirement: Versioned SQLite migrations and automatic backups
`runs.db` SHALL enforce linear forward-only schema versions (V1–V5), fail fast on newer-than-supported schemas, create a parameterized `VACUUM INTO` snapshot (`runs.db.pre-v<N>`, retaining newest 3) before every migration, and rotate daily automatic backups under `backups/` (retaining newest 7).
