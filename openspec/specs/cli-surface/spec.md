# CLI Surface

## Requirements

### Requirement: Full non-Touch-ID capability parity
Every non-Touch-ID action in `Coffer.app` SHALL exist in the zero-Keychain `coffer` CLI across `status`, `doctor`, `daemon`, `tool`/`tools`, `mcp`, `secret`, `provider`, `proxy`, `run`, `session`, `approval`, `skill`, `kb`, `agents`, `sync`, `usage`, `log`, `resume`, `channel`, `db`, `service`, `update`, `uninstall`, `notify`, `config`, `migrate`, `completions`, and `support-bundle`.

### Requirement: Semantic exit codes, completions, and NO_COLOR
`coffer` SHALL exit `0` on success, `1` on generic failure, `2` on argument/usage errors, `3` on `approval_required`, and `4` on `daemon_unreachable`. `coffer completions <zsh|bash|fish>` SHALL emit shell completions; human output SHALL honor `NO_COLOR` and TTY detection while `--json` stays ANSI-free.

### Requirement: Self-healing doctor and redacted support bundle
`coffer doctor --fix [--dry-run] [--json]` SHALL safely repair `0700`/`0600` permissions, unowned stale sockets, and broken agent symlinks. `coffer support-bundle [--out <path>]` SHALL export a `0600` `.tar.gz` with all secrets/tokens redacted and `$HOME` anonymized to `~`.

### Requirement: Bounded tool output with redacted spill-to-disk
HTTP and MCP tool outputs SHALL apply `StreamMasker` redaction before enforcing a size cap (default 64 KiB, overridable via `COFFER_TOOL_MAX_OUTPUT_BYTES`). Oversized outputs SHALL spill atomically (`0600`) under `local/tmp/tool-outputs/<trace_id>.json` with TTL cleanup and return a preview with `truncated: true`, `full_output_path`, and `next_action`.

### Requirement: Zero-privilege approval boundary on CLI
On macOS Tier 1, `coffer` CLI SHALL carry zero Keychain entitlements, never link `Security.framework`, and never expose `approve` or `reject` subcommands for hardware-presence approvals.

### Requirement: AI-Native machine-readable JSON contract
Every `coffer` subcommand SHALL support `--json` output. Failure responses SHALL return a structured `AgentErrorEnvelope` (`error_code`, `message`, `request_state`, `next_action`) suitable for automated agent recovery without scraping human prose.

### Requirement: Safe diagnostics and dry-run previews
`coffer doctor --json` SHALL report daemon reachability, active security tier, proxy health, agent symlink status, and knowledge/sync checks. `coffer tool call --dry-run` SHALL render the resolved request with redacted secrets without transmitting bytes to the upstream service.

### Requirement: Correlated trace IDs and log CLI
Every CLI, MCP-shim, daemon, and model-proxy request SHALL carry and echo a sanitized `X-Coffer-Trace` header (at most 64 safe chars). `coffer log` SHALL query audit logs by default and support `--daemon`, `--mcp` (`--stderr --server`), `--trace`, `--level`, `--limit`, `--since`, and `--json`.

### Requirement: Task-tagged proxy usage telemetry
The local model proxy SHALL record optional task attribution (`X-Coffer-Task-Id` header or `/t/<task_id>/` URL prefix, both stripped before upstream forwarding), queryable via `coffer usage --by-task [--task <id>] [--since <window>] --json`.

### Requirement: Experiment flags registry
Experimental feature flags SHALL live in `local/experiments.toml`, be managed via `coffer config experiment list|enable|disable|reset`, fail closed on unregistered keys (`unknown_experiment`), and never weaken security boundaries.

### Requirement: Service lifecycle, backups, and notifications
`coffer` SHALL provide `service install|uninstall|status|restart`, `update check`, `db status|backup`, and deduplicated `notify --system --title --text [--key] [--resolved] --json`.

### Requirement: Non-destructive v1 migration and clean uninstall
`coffer migrate from-v1 --source --target [--dry-run]` SHALL migrate legacy `v0.x` state into a distinct target directory without mutating the source. `coffer uninstall [--dry-run] [--purge-vault] [--yes]` SHALL preserve `vault/` unless explicitly purged.
