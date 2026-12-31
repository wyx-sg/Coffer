# Vault, Config, Crypto, and SQLite Formats

> Source of truth: `crates/axrel-domain/src/crypto.rs`, `key_backup.rs`, `crates/axrel-app/src/mcp_config.rs`, `crates/axrel-infra/src/providers.rs`, `skill_config.rs`, `sqlite_migrate.rs`, `sqlite_channels.rs`, `sqlite_approvals.rs`, `sync/state.rs`, `sync/records.rs`, `sync/identity.rs`, `sync/pair_codec.rs`.

Default root directory is `~/.axrel` in release builds and `~/.axrel-v2` in debug builds (`debug_assertions`).

## 1. Declarative Vault Configs (`~/.axrel/vault/`)

### `vault/mcp.toml`

Upstream MCP server definitions (structured three-way merged by `name` during sync):

```toml
[[server]]
name = "playwright"
enabled = true              # optional; default true
transport = "stdio"
command = "npx"
args = ["@playwright/mcp@latest"]

[server.env]
API_TOKEN = "secret://playwright-token"

[[server]]
name = "linear"
enabled = true
transport = "http"
url = "https://mcp.linear.app/mcp"

[server.headers]
Authorization = "Bearer secret://linear-token"
```

### `vault/providers.toml`

Upstream LLM providers served by `axrel-proxy` (structured three-way merged by `name` during sync):

```toml
[[provider]]
name = "anthropic"
kind = "anthropic"          # "anthropic" | "openai" | "gemini"
base_url = "https://api.anthropic.com"
secret = "secret://anthropic-key"
enabled = true              # optional; default true
models = ["claude-sonnet-4-5", "claude-opus-4-5"]

[provider.model_windows]
"claude-sonnet-4-5" = 200000
```

### `vault/skills.toml`

Skill enable toggles and import provenance (structured three-way merged by `name` during sync):

```toml
[[skill]]
name = "release-checklist"
enabled = true              # default true
source_kind = "git"         # optional: "local" | "archive" | "git" | "adopted"
source = "https://github.com/org/skills"
url = "https://github.com/org/skills"
ref_name = "main"           # alias: "ref"
subpath = "skills/release-checklist"
commit = "a1b2c3d4"
original_path = "/path/if/adopted"
```

Machine-local agent enable toggles live in `~/.axrel/local/agents.toml` (`[[agent]]` with `id` and `enabled`, never synced).

## 2. Encrypted Secret Frame (`CF2\x01`)

Each secret `secret://<name>` (allowed chars: `[A-Za-z0-9._-]`) is stored as binary ciphertext at `~/.axrel/vault/secrets/<name>.enc`.

- **Subkey derivation (`HKDF-SHA256`, empty salt, 32-byte master IKM)**:
  - `K_secret_v2`: `info = "axrel/secret-aead/v2"` (secret encryption)
  - `K_grant_v2`: `info = "axrel/presence-grant/v2"` (`PresenceGrant` HMAC)
  - `K_seal_v2`: `info = "axrel/boundary-seal/v2"` (`tools.sealed.json` & `bindings.sealed.json` HMAC)
- **Cipher**: `XChaCha20-Poly1305` with fresh 24-byte OS-random nonce.
- **Binary layout**:
  ```text
  +------------+---------------+------------------------+
  | Magic (4B) | Nonce (24B)   | Ciphertext || Tag(16B) |
  | "CF2\x01"  | random XNonce | XChaCha20-Poly1305     |
  +------------+---------------+------------------------+
  ```
- **AAD**: `"CF2\x01" || u32_be(len(name_bytes)) || name_bytes` (binds ciphertext to the exact secret name, preventing cross-file swap attacks).

## 3. Encrypted Master Key Backup (`.cfk` v2)

Exported with mode `0600` (overwrite refused unless `--force`):

```json
{
  "axrel_master_key_backup": 2,
  "fingerprint": "a1b2c3d4e5f6",
  "kdf": {
    "name": "argon2id",
    "salt_b64": "<base64 of 16-byte random salt>",
    "m_cost_kib": 65536,
    "t_cost": 3,
    "p_cost": 1
  },
  "cipher": "xchacha20-poly1305",
  "nonce_b64": "<base64 of 24-byte random nonce>",
  "ciphertext_b64": "<base64 of encrypted 32-byte master key + 16B tag>"
}
```

- **Fingerprint**: First 12 lowercase hex chars of `SHA-256(master_key)`.
- **Passphrase minimum**: 8 Unicode scalar values.
- **KDF bounds enforced on decrypt**: `19456 <= m_cost_kib <= 262144` (19–256 MiB outside unit tests), `2 <= t_cost <= 10`, `1 <= p_cost <= 4`.
- **AAD**: Full-header AAD `"axrel-master-key-backup/v2-header\0{fingerprint}\0{kdf.name}\0{salt_b64}\0{m}:{t}:{p}\0{cipher}"` (legacy `"axrel-master-key-backup/v2\0" || fingerprint_ascii` accepted as decrypt-only fallback). Decrypted key fingerprint is re-checked against `envelope.fingerprint`.

## 4. Sync Metadata (`vault/.axrel/` and `local/sync/`)

### Synced under `vault/.axrel/`

| Path | Format | Purpose |
|---|---|---|
| `.axrel/vault.toml` | TOML | `format` (`2`), `vault_id` (`v_<32hex>`), `key_fingerprint`, `created_at` (RFC 3339) |
| `.axrel/sync.toml` | TOML | `max_file_size` (default `"10MB"`), `exclude = [...]`, `allow_large = [...]` |
| `.axrel/machines/<machine_id>.toml` | TOML | `machine_id` (`m_<32hex>`), `name`, `platform`, `axrel_version`, `key_fingerprint`, `last_sync_at`, `device_pubkey` (`ssh-ed25519 ...`), `pairing_pubkey` (X25519 base64) |
| `.axrel/conflicts/<conflict_id>.toml` | TOML | `id` (`c_<32hex>`), `path`, `kind` (`both_changed`/`edit_vs_delete`/`binary`/`invalid_merge`), `kept`, `other`, `base_blob`, `created_by_round`, `created_at` |
| `.axrel/keyshares/<machine_id>.request.json` | JSON | Pending pairing request (`version`, `machine_id`, `name`, `device_pubkey`, `pairing_pubkey`, `vault_id`, `created_at`) |
| `.axrel/keyshares/<machine_id>.bin` | JSON | Auth-mode HPKE keyshare (`version`, `request_id`, `machine_id`, `vault_id`, `fingerprint`, `from_machine`, `code`, `encapped_key`, `ciphertext`); deleted after consumption |

### Machine-Local under `local/sync/` (Never Synced, `0700`/`0600`)

| Path | Purpose |
|---|---|
| `device.seed` | 32-byte hex seed deriving the Ed25519 commit-signing seed (`axrel/device-signing-key/v1`) only; the X25519 pairing secret (`pairing-x25519-v1`) is stored independently in macOS Data Protection Keychain (or `local/pairing.key` in debug builds) |
| `device_signing_key` | OpenSSH private key generated from `device.seed` for repo-local `gpg.format=ssh` |
| `trusted.toml` | Trusted `machine_id -> ssh-ed25519 ...` map (rendered to `allowed_signers` for `git log %G?`) |
| `state.toml` | Local remote URL, branch, `last_seen_remote_tip`, pause/backoff state, allowlists (`plaintext_allow_hashes`, deletion allows) |
| `holds/<hold_id>.json` | Local plaintext/deletion hold records (values omitted) |
| `undo/<conflict_id>.json` | Local conflict resolution undo snapshot |

## 5. Runtime SQLite Database (`~/.axrel/runs.db`)

Single-writer SQLite in `WAL` mode (`synchronous = NORMAL`, `foreign_keys = ON`, `busy_timeout = 5s`). Linear forward-only `PRAGMA user_version` migrations **V1 → V6**:

- **Migration safety**: Refuses v1 Alembic databases (`alembic_version` table -> `v1_layout_detected`) and newer-than-supported schemas (`database_schema_too_new`). Before migrating an existing DB, writes a `0600` `VACUUM INTO` snapshot `runs.db.pre-v<N>` (retaining newest 3). Daily automatic backups rotate under `~/.axrel/backups/` (retaining newest 7).

| Schema Version | Tables | Purpose |
|---|---|---|
| **V1** | `audit_log`, `proxy_usage`, `remote_sessions` | Security audit trail, raw proxy token/cache/TTFT telemetry, channel session mirror for `axrel resume` |
| **V2** | `channel_conversations`, `channel_thread_conversations`, `channel_thread_history`, `channel_thread_cursors`, `channel_replies`, `channel_poll_offsets` | Persistent channel thread bindings, parallel DM ordinals, reply IDs, Telegram poll offsets |
| **V3** | `approvals`, `provider_health` | Pending/resolved/consumed `PresenceGrant` approvals (unique pending `business_key`, cap 16), cached provider health probes |
| **V4** | `mcp_invocations`, `schema_migrations` (+ `trace_id`/`task_id` columns on `audit_log`/`proxy_usage`) | Structured MCP invocation logs, trace correlation, task-tagged proxy usage |
| **V5** | `sync_rounds`, `sync_round_files` | Sync round execution history and per-file inbound/outbound changes |
| **V6** | Composite query indexes | Performance indexes on `approvals`, `remote_sessions`, and `mcp_invocations` |
