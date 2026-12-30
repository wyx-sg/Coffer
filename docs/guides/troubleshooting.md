# Troubleshooting

Start every investigation with `axrel doctor --json` — it checks daemon reachability, active security tier, proxy health, untrusted proxy environment variables, agent symlink drift, knowledge lint, and sync status in one command.

## 1. Inspect Health & Correlated Logs

```bash
# Full machine-readable diagnostics
axrel doctor --json

# Audit log (default: approvals, secret resolves, sync rounds, policy mutations)
axrel log --limit 30

# Structured daemon NDJSON logs filtered by severity or window
axrel log --daemon --level warn --since 2h

# Upstream MCP invocation log or raw stderr of one MCP server
axrel log --mcp --limit 20
axrel log --mcp --server playwright --stderr

# Trace one end-to-end request across CLI, daemon, MCP shim, and proxy
axrel log --trace <X-Axrel-Trace-ID> --json
```

## 2. Common Issues & Fixes

### `daemon_unreachable`

The CLI could not connect to `~/.axrel/run/{agent,admin}.sock` (or `~/.axrel-v2/run/{agent,admin}.sock` in debug builds).

1. Launch **Axrel.app** (or check `axrel service status` / `axrel service restart` if using the LaunchAgent).
2. Verify socket directory permissions are `0700` owned by your UID.

### Touch ID / `presence_unavailable`, `presence_busy`, or `presence_rate_limited`

- **`presence_unavailable`**: On signed macOS builds, Touch ID (`LAContext`) only runs inside an active Aqua GUI session via `Axrel.app`. Over SSH or headless shells, hardware presence fails closed by design — approve pending items on your Mac's `Axrel.app` Menu Bar.
- **`presence_busy`**: Another Touch ID prompt is currently open; complete or dismiss it and retry.
- **`presence_rate_limited`**: More than 5 presence prompts occurred within 60 seconds; wait 60 seconds before retrying.

### `key_differs` or Locked Secrets After Joining a Vault

Your local Keychain master key fingerprint does not match `vault/.axrel/vault.toml`. Secret writes are blocked (`409 key_differs`) to prevent mixing keys inside one vault.

- Check fingerprints with `axrel secret key fingerprint` and `axrel sync status`.
- Either complete **HPKE device pairing** (`axrel sync pair` → approve on existing Mac → `axrel sync now`) or import an encrypted `.cfk` backup (`axrel secret key preview <file>` then `axrel secret key import <file>`).

### `unverified_changes` During Sync

A fetched commit in the remote Git repository is unsigned, has an invalid signature, or was signed by a machine not listed in `~/.axrel/local/sync/trusted.toml`.

1. Inspect the remote commits: `git -C ~/.axrel/vault log --show-signature origin/main -n 5`.
2. If the commit came from your own new Mac, pair it via `axrel sync pair` (on the new Mac) and approve the 6-digit SAS code in **Axrel.app → Sync** (Touch ID) on your existing Mac so its Ed25519 key is added to `trusted.toml`.
3. Never bypass `trusted.toml` for unexpected remote edits; investigate the remote repository first.

### Provider Health `key_rejected` or Local Proxy Issues

```bash
# Force a token-free model-list health probe
axrel provider health --all --refresh

# Rotate all per-agent local proxy bearer tokens and re-project bound hosts
axrel proxy token --rotate
```

If `axrel doctor` warns about `untrusted_proxy_env`, your shell exports `HTTP_PROXY`/`SSL_CERT_FILE`/etc.; signed `Axrel.app --daemon` and `axrel-proxy` strip those variables automatically, and `NO_PROXY` is projected for Claude Code so local loopback proxy requests never bounce through a corporate proxy.

### `v1_layout_detected` or `database_schema_too_new`

- **`v1_layout_detected`**: You pointed v2 at a legacy Python `v0.x` vault or Alembic `runs.db`. Run a non-destructive dry-run migration into a staging directory (`axrel migrate from-v1 --source ~/.axrel --target ~/.axrel-v2-staging --dry-run --json`) and follow [docs/operations/v1-to-v2-cutover.md](../operations/v1-to-v2-cutover.md).
- **`database_schema_too_new`**: Your `runs.db` was upgraded by a newer Axrel version; inspect with `axrel db status` and upgrade Axrel rather than downgrading.

### `policy_tampered`

`~/.axrel/local/policy/tools.sealed.json` failed HMAC-SHA256 verification and has failed closed to `destructive`. If you manually edited or synced `local/policy/`, restore from a local backup or re-initialize the policy file after verifying no unauthorized process modified it.

## 3. Clean Uninstall

Axrel's uninstaller restores all four agent hosts (`axrel agents unsync`), removes the LaunchAgent, and **preserves `~/.axrel/vault/` by default**:

```bash
# Preview every action first (read-only)
axrel uninstall --dry-run

# Uninstall while preserving your vault
axrel uninstall --yes

# Only if you want to permanently delete ~/.axrel/vault/ as well:
axrel uninstall --purge-vault --yes
```

If installed via Homebrew Cask, finish with `brew uninstall --cask axrel`. See [docs/protocols/error-codes.md](../protocols/error-codes.md) for the full `error_code` table.
