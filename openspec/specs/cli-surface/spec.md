# CLI Surface

## Requirements

### Requirement: Full capability parity with the desktop app
Every non-Touch-ID action in Coffer.app SHALL exist in coffer CLI covering status, doctor, daemon status, tool/tools, secret, provider, proxy token, run, session, approval, skill, kb, agents, sync, usage, log, resume, channel, db, service, update check, uninstall, notify, config experiment, migrate from-v1; macOS Tier 1 CLI SHALL never expose approve or reject.

### Requirement: AI-Native machine-readable JSON contract
Every `coffer` subcommand SHALL support `--json` output. Failure responses SHALL return structured fields (`error_code`, `message`, `request_state`, `next_action`) suitable for automated agent decision-making and recovery without scraping human prose.

### Requirement: Safe diagnostics and dry-run previews
`coffer doctor --json` SHALL report daemon reachability, active security tier, proxy health, agent symlink status, and knowledge/sync checks. `coffer tool call --dry-run` SHALL render the resolved request with redacted secrets without transmitting bytes to the upstream service.

### Requirement: Correlated trace IDs and log CLI
Every CLI, MCP-shim, daemon, and model-proxy request SHALL carry and echo a sanitized `X-Coffer-Trace` header (at most 64 safe chars). `coffer log` SHALL query audit logs by default and support `--daemon`, `--mcp`, `--trace`, `--limit`, `--since`, and `--json`.

### Requirement: Task-tagged proxy usage and experiment flags
The local model proxy SHALL record optional task attribution (`X-Coffer-Task-Id` or `/t/<task_id>/` prefix, both stripped before upstream forwarding) queryable via `coffer usage --by-task --json`. Experimental flags SHALL live in `local/experiments.toml`, be managed via `coffer config experiment`, and never weaken security boundaries.

### Requirement: Lifecycle ops, system notifications, and non-destructive v1 migration
`coffer` SHALL provide `service install|uninstall|status`, `update check`, `uninstall [--dry-run] [--purge-vault]`, `db status|backup`, `notify --system --title --text [--key] [--resolved] [--json]`, and non-destructive `migrate from-v1 --source --target [--dry-run]`.
