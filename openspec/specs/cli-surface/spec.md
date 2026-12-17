# CLI Surface

## Requirements

### Requirement: Full capability parity with the desktop app
Every non-Touch-ID action in `Coffer.app` SHALL exist in `coffer` CLI (`status`, `doctor`, `tool`, `tools`, `secret`, `provider`, `proxy token`, `run`, `session`, `approval request|status|list|verify`, `skill`, `kb`, `agents status|sync|unsync|enable|disable`, `vault`, `usage`, `log`, `resume`, `channel`); macOS Tier 1 CLI SHALL never expose `approve` or `reject`.

### Requirement: AI-Native machine-readable JSON contract
Every `coffer` subcommand SHALL support `--json` output. Failure responses SHALL return structured fields (`error_code`, `message`, `request_state`, `next_action`) suitable for automated agent decision-making and recovery without scraping human prose.

### Requirement: Safe diagnostics and dry-run previews
`coffer doctor --json` SHALL report daemon reachability, active security tier, proxy health, and agent symlink status. `coffer tool call --dry-run` SHALL render the resolved request with redacted secrets without transmitting bytes to the upstream service.
