# Vault Storage

## Requirements

### Requirement: Three-store local layout
Coffer SHALL use `~/.coffer/vault/` Git repo (`http-tools/`, `mcp.toml`, `providers.toml`, `skills/`, `skills.toml`, `knowledge/`, `instructions/global.md`, `secrets/*.enc`, `.coffer/`), `~/.coffer/local/` (sealed policy/bindings, `agents.toml`, `channels.toml`, `preferences.toml`, `config-backups/`, `kb-index.db`, local sync state, migrated `backup/work.sql`), and `~/.coffer/runs.db` SQLite WAL.

### Requirement: Multi-machine sync via Git transport and Coffer policy
Coffer SHALL sync `vault/` between machines via one private Git repository per `vault_id` under Coffer-owned safety rules (see `vault-sync/spec.md`), keeping `~/.coffer/local/` and `~/.coffer/runs.db` strictly machine-local. Encrypted `.cfk` backups and HPKE pairing transfer the vault master key out-of-band.

### Requirement: Dev isolation and one-off v1 migration
Debug builds (`debug_assertions`) SHALL default to `~/.coffer-v2` to avoid colliding with an active `v0.x` installation. Legacy `v0.x` Fernet secrets SHALL be migrated via explicit offline `coffer migrate from-v1` (signed `Coffer.app` for Keychain mode) rather than permanent dual-read runtime crypto.

### Requirement: Versioned SQLite migrations and automatic backups
`runs.db` SHALL enforce linear forward-only schema versions (V1–V6), fail fast on newer-than-supported schemas or v1 `alembic_version` databases, create a parameterized `VACUUM INTO` snapshot (`runs.db.pre-v<N>`, retaining newest 3) before every migration, and rotate daily automatic backups under `backups/` (retaining newest 7).
