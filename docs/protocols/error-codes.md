# Error Codes & `request_state` Retry Matrix

> Source of truth: `crates/axrel-ipc/src/lib.rs`, `crates/axrel-domain/src/types.rs`, `crates/axrel-daemon/src/`, `crates/axrel-cli/src/`, `crates/axrel-infra/src/sync/`.

All machine-readable CLI failures (`--json`) and daemon HTTP error responses return a uniform `AgentErrorEnvelope` (CLI `--json` envelopes also include `trace_id`):

```json
{
  "error_code": "approval_required",
  "message": "destructive tool 'jira:delete_issue' (live) requires human approval (id=apr_..., digest=9f86d081884c)",
  "request_state": "not_sent",
  "next_action": "Approve the request, then retry with `--approval-id apr_...`",
  "trace_id": "18f67105de6ac278"
}
```

## 0. Semantic CLI Exit Codes

| Exit Code | Meaning |
|---|---|
| `0` | Success |
| `1` | Runtime, upstream, policy, or storage error |
| `2` | Usage, CLI argument, or invalid input error (`usage_error`, `invalid_*`) |
| `3` | Human Touch ID approval required (`approval_required`, `secret_binding_required`) |
| `4` | Local Axrel daemon unreachable (`daemon_unreachable`) |

## 1. `request_state` Retry Decision Matrix

Every tool invocation response and error envelope reports `request_state` (`not_sent | sent_unknown | completed`). `RiskLevel::allows_auto_retry` enforces the following rules:

| Risk Level | `not_sent` | `sent_unknown` | `completed` |
|---|---|---|---|
| `read` | **Safe to auto-retry** (with backoff) | Do **not** auto-retry blindly; inspect logs or verify idempotency | Do **not** auto-retry; inspect upstream error output |
| `write` | Do **not** auto-retry; fix cause and let caller decide | **Never auto-retry**; verify upstream state before repeating | Do **not** auto-retry; inspect upstream error output |
| `destructive` | **Never auto-retry**; requires human approval (`--approval-id`) | **Never auto-retry**; verify upstream state manually | Do **not** auto-retry; inspect upstream error output |

- Connect/builder/policy/validation failures before bytes leave Axrel report `not_sent`.
- Mid-flight timeouts, broken stdio pipes after write, or response-read errors report `sent_unknown`.
- Upstream RPC/HTTP error responses after a completed exchange report `completed`.

## 2. Error Code Reference

### Control Plane & Connectivity

| `error_code` | Typical HTTP / Layer | Meaning & Recommended Action |
|---|---|---|
| `daemon_unreachable` | CLI | UDS socket `~/.axrel/run/{agent,admin}.sock` unreachable; start `Axrel.app` or run `axrel daemon` |
| `daemon_transport_error` | CLI | UDS I/O or HTTP error mid-request (`request_state = sent_unknown`); check `axrel doctor --json` |
| `daemon_http_error` | CLI | Non-2xx daemon response without a JSON `AgentErrorEnvelope` |
| `peer_not_authorized` | `403` | UDS caller failed signed `Axrel.app` (`LOCAL_PEERTOKEN` + `SecCodeCheckValidity`) verification |
| `v1_layout_detected` | CLI / Startup | Legacy `v0.x` vault or Alembic `runs.db` detected; run `axrel migrate from-v1` |
| `database_schema_too_new` | CLI / Startup | `runs.db` `user_version` is newer than this Axrel binary supports; upgrade Axrel |

### Approvals & Human Presence

| `error_code` | HTTP | Meaning & Recommended Action |
|---|---|---|
| `approval_required` | `403` | Destructive tool call or unbound `secret://` destination queued a pending approval; approve via Touch ID in `Axrel.app` and retry (passing `--approval-id` for destructive tools) |
| `approval_invalid` | `403` | Provided `--approval-id` failed grant verification (wrong digest, wrong kind, already consumed, expired, or invalid HMAC) |
| `approval_not_found` | `404` | Approval ID does not exist |
| `approval_already_resolved` | `409` | Approval was already approved or denied |
| `approval_changed` | `409` | Pending approval row mutated while awaiting review; refresh and re-review |
| `approval_expired` | `410` | Approval TTL elapsed; submit a new request |
| `approval_queue_full` | `429` | Pending approval cap (`16`) reached; resolve pending items in `Axrel.app` |
| `invalid_approval_kind` | `400` | External caller attempted to create a non-`external_r3` approval kind |
| `presence_denied` | `403` | Human canceled or failed Touch ID / system authentication |
| `presence_busy` | `409` | Another Touch ID prompt is already active; finish or dismiss it first |
| `presence_rate_limited` | `429` | Exceeded 5 presence prompts per 60 seconds; wait before retrying |
| `presence_timeout` | `503` | Touch ID prompt timed out (default 60s) |
| `presence_unavailable` | `503` | Hardware presence unavailable (e.g. headless/SSH session outside signed `Axrel.app` Aqua GUI) |

### Tools, MCP & Policy

| `error_code` | HTTP | Meaning & Recommended Action |
|---|---|---|
| `tool_not_found` | `404` | Unknown `{namespace}:{name}` tool; run `axrel tool search` or `axrel tools list` |
| `tool_disabled` | `403` | Tool disabled in sealed policy (`axrel tools enable <name>` to re-enable) |
| `tool_not_allowed_for_agent` | `403` | Tool's `tool_reach` excludes the caller's `x-axrel-agent` identity |
| `invalid_tool_args` | `400` | Arguments failed JSON Schema validation, missing path param, or invalid body template |
| `invalid_tool_policy` | `400` | Invalid risk level or policy mutation payload |
| `policy_tampered` | `403` | `local/policy/tools.sealed.json` HMAC verification failed (fail-closed) |
| `unknown_env` | `400` | Requested HTTP tool environment not defined in `[env.*]` |
| `tool_group_not_found` | `404` | Unknown HTTP tool group name |
| `tool_transport_error` | `502` | HTTP or MCP transport error; obey `request_state` before any retry |
| `mcp_server_not_found` | `404` | Unknown upstream MCP server name |
| `mcp_auth_rejected` | `502` | Upstream MCP server rejected credentials (`request_state = not_sent`) |
| `mcp_session_expired` | `502` | Upstream MCP session expired (`request_state = sent_unknown`) |
| `mcp_tool_error` | `502` | Upstream MCP returned a JSON-RPC error (`request_state = completed`) |
| `mcp_refresh_failed` | `502` | Failed to refresh upstream MCP tool catalog |

### Secrets, Keys & Providers

| `error_code` | HTTP | Meaning & Recommended Action |
|---|---|---|
| `secret_not_found` | `404` | `secret://<name>` does not exist; store it with `axrel secret set` |
| `secret_binding_required` | `403` | Provider secret lacks an approved destination binding; approve in `Axrel.app` |
| `invalid_secret_ref` | `400` | Malformed secret URI or disallowed characters |
| `key_differs` | `409` | Local master key fingerprint differs from `vault/.axrel/vault.toml`; pair or import `.cfk` backup before writing secrets |
| `invalid_backup` | `400` | `.cfk` file is not a valid v2 backup envelope |
| `backup_decrypt_failed` | `400` / `500` | Wrong passphrase, tampered `.cfk`, or fingerprint mismatch |
| `file_exists` | `409` | Export target `.cfk` path already exists (pass `--force` or pick a new path) |
| `provider_not_found` | `404` | Unknown provider name in `vault/providers.toml` |
| `provider_disabled` | `400` | Cannot project or probe a disabled provider |
| `provider_projection_unsupported` | `400` | Host does not support provider projection (e.g. `antigravity`) |
| `config_file_stale` | `409` | Target host or channel config changed concurrently; re-read and retry |

### Vault Sync & Device Pairing

| `error_code` | HTTP | Meaning & Recommended Action |
|---|---|---|
| `sync_not_configured` | `412` | No Git remote configured; run `axrel sync remote set <url>` or `axrel sync join <url>` |
| `sync_offline` | `502` | Remote unreachable due to network offline state |
| `sync_remote_unreachable` | `502` | Git remote could not be contacted |
| `sync_auth_failed` | `401` | SSH key or Git credential helper failed to authenticate to the remote |
| `sync_push_rejected` | `400` | Non-force push rejected after 3 retries; run `axrel sync now` again |
| `sync_head_changed` | `409` | Vault HEAD moved since conflict/machine view was loaded; refresh and retry |
| `sync_path_tracked` | `400` | Cannot mark an already-tracked file local-only without deletion review |
| `sync_unsafe_path` / `sync_unsafe_symlink` | `400` | Vault path traversal or symlink escaping `vault/` rejected |
| `unverified_changes` | `409` | Remote contains unsigned commits or commits signed by a machine not in `local/sync/trusted.toml`; inspect remote history or pair the machine |
| `remote_rewritten` | `400` | Remote tip is no longer a descendant of `last_seen_remote_tip` (history rewrite detected) |
| `remote_too_new` | `400` | Remote `vault.toml` format exceeds supported format `2`; upgrade Axrel |
| `vault_id_mismatch` | `409` | Remote `vault_id` does not match the local vault |
| `vault_in_cloud_folder` | `400` | Vault path resides inside a cloud-synced folder (iCloud/Dropbox/OneDrive) |
| `v1_sync_unsupported` / `not_axrel_vault` | `400` | Remote contains a legacy v1 `manifest.json` or is not an Axrel v2 vault |
| `remote_not_empty` | `409` | `sync remote set` expects an empty remote or the same `vault_id`; use `sync join` instead |
| `conflict_not_found` / `conflict_undo_stale` | `404` / `400` | Conflict record missing or HEAD advanced past the undoable resolution |
| `hold_not_found` / `hold_stale` | `404` / `400` | Plaintext or deletion hold no longer applies |
| `pair_request_not_found` | `404` | Pairing request ID not present under `.axrel/keyshares/` |
| `pair_code_mismatch` / `pair_keyshare_untrusted` / `pair_open_failed` | `400` | SAS mismatch, untrusted sender, or HPKE decryption failure during pairing |

### Channels, Agents, Knowledge & Ops

| `error_code` | HTTP / Layer | Meaning & Recommended Action |
|---|---|---|
| `channel_not_found` | `404` | Unknown channel UID or name |
| `channel_notify_read_only` | `403` | Non-owner read-only turn attempted `axrel__channel_notify` |
| `turn_token_required` | `403` | `axrel__channel_read_thread` called without a valid `AXREL_CHANNEL_TURN_TOKEN` |
| `agent_not_found` | `404` | Unknown agent ID (valid: `claude`, `codex`, `antigravity`, `opencode`) |
| `skill_not_found` | `404` | Skill slug does not exist under `vault/skills/` |
| `unknown_experiment` | `400` | Experiment key is not registered (fail-closed) |
| `path_outside_vault` | `400` / `403` | Requested path escapes `vault/` or `vault/knowledge/` |
| `confirmation_required` | CLI | Destructive CLI command (`axrel uninstall`) requires `--yes` or `--dry-run` |
