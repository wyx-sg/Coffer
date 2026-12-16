# Vault Storage

## Requirements

### Requirement: Three-store local layout
Coffer SHALL store user state in three locations: `~/.coffer/vault/` (plain Git repository for `http-tools/*.toml`, `mcp.toml`, `skills/`, `knowledge/`, `secrets/*.enc`), `~/.coffer/local/` (HMAC-sealed bindings/policy and runtime state), and `~/.coffer/runs.db` (single-writer SQLite WAL for audit, proxy usage, and remote sessions).

### Requirement: Git backup and machine migration
Coffer SHALL delegate backup and machine restore to the system `git` CLI via `coffer vault push`, `coffer vault pull`, and `coffer init --from <git-url>`, paired with an Argon2id-encrypted `.cfk` master key backup. Real-time multi-machine conflict resolution is explicitly out of scope.

### Requirement: Dev isolation and one-off v1 migration
Debug builds (`debug_assertions`) SHALL default to `~/.coffer-v2` to avoid colliding with an active `v0.x` installation. Legacy `v0.x` Fernet secrets SHALL be migrated via an explicit offline `coffer migrate-v1` command rather than permanent dual-read runtime crypto.
