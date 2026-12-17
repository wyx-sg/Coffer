# Vault Storage

## Requirements

### Requirement: Three-store local layout
Coffer SHALL use `~/.coffer/vault/` Git repo (`http-tools/`, `mcp.toml`, `skills/`, `skills.toml`, `knowledge/`, `instructions/global.md`, `secrets/*.enc`), `~/.coffer/local/` (sealed policy/bindings, `agents.toml`, `config-backups/`, derived `kb-index.db`), and `~/.coffer/runs.db` single-writer SQLite WAL (audit, usage, sessions, channels V2, approvals/health V3).

### Requirement: Git backup and machine migration
Coffer SHALL delegate backup and machine restore to the system `git` CLI via `coffer vault push`, `coffer vault pull`, and `coffer vault init --from <git-url>`, paired with an Argon2id-encrypted `.cfk` master key backup. Real-time multi-machine conflict resolution is explicitly out of scope.

### Requirement: Dev isolation and one-off v1 migration
Debug builds (`debug_assertions`) SHALL default to `~/.coffer-v2` to avoid colliding with an active `v0.x` installation. Legacy `v0.x` Fernet secrets SHALL be migrated via explicit offline `coffer migrate from-v1` (signed `Coffer.app` for Keychain mode) rather than permanent dual-read runtime crypto.

### Requirement: Knowledge collection rules and four-signal search
Knowledge SHALL use pure Markdown with collection README (`rules`/`entry`/`uploads`/`stale_days`/`visibility`/`allow_group_chat`), page frontmatter (`title`/`aliases`/`sources`/`verified_at` fallback `verified`/`applies_to`), link lint, and four-signal search (identifier, CJK BM25 fields, bilingual aliases, 1-hop graph) with filters and group private exclusion.

### Requirement: Versioned SQLite migrations and automatic backups
`runs.db` SHALL enforce linear forward-only schema versions (V1–V4), fail fast on newer-than-supported schemas, create a parameterized `VACUUM INTO` snapshot (`runs.db.pre-v<N>`, retaining newest 3) before every migration, and rotate daily automatic backups under `backups/` (retaining newest 7).
