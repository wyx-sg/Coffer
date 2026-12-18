# Desktop App

## Requirements

### Requirement: Menu Bar First calm control center
`Coffer.app` SHALL run as a macOS Menu Bar app showing daemon/proxy health, today's raw token and cache-hit metrics, the Approval Inbox (Touch ID for `destructive` calls, new `secret://` bindings, policy downgrades), and recent channel conversations with resume commands.

### Requirement: Object destinations with Sync and Settings in the sidebar
The main window SHALL present seven object sidebar items (`Agents`, `Tools`, `Skills`, `Knowledge`, `Secrets`, `Providers`, `Channels`) plus `Sync`, with `Settings` pinned in the footer, paired with a hash router (`?q=` search), `⌘K` palette, and native light/dark themes.

### Requirement: Config parity and read-only content boundaries
Product configuration (Agents, Tools, Skills, Secrets, Providers, Channels, Settings) SHALL be fully operable in the UI with CLI parity; content/declarative files stay in external editors without embedded `<textarea>`/Markdown editors or form builders. MCP Prompts/Resources and per-tool enable, risk and agent reach SHALL be supported.

### Requirement: Unified cards, search and navigation
Card pages SHALL use compact auto-height `EntityCard` grids, unified status pills and toggle switches, page-toolbar search (`?q=`), empty/error states, and external-editor handoff. Agents list four hosts with Skills/MCP/channel Sessions and open directly without an `Open` button; Channels merge sessions; Knowledge opens docs externally with Documents/Sources/Problems and Undo trash.

### Requirement: UDS-only IPC with zero production TCP surface
`Coffer.app` SHALL proxy all WebView API requests to the local daemon exclusively over Unix Domain Socket through Tauri IPC, exposing zero TCP control-plane ports in release builds. Sensitive approval resolve, secret reveal and key export/import routes SHALL use dedicated presence-gated Tauri commands.

### Requirement: Deduplicated native health notifications
`Coffer.app` SHALL emit macOS system notifications from Rust with zero WebView notification permissions for daemon crashes, channel disconnects, pending Touch ID approvals, and external `POST /v1/notifications/system` alerts, notifying once per incident key and once on recovery.

### Requirement: Signed in-app updates, autostart, and clean uninstall
`Coffer.app` SHALL manage opt-in macOS LaunchAgent autostart, verify update archives against a compile-time public key before user-confirmed install (running `coffer doctor` and `work doctor` after upgrade), and support clean uninstall preserving `vault/` unless explicitly purged with Touch ID.

### Requirement: Dedicated Sync workspace with safe setup and recovery
The primary sidebar SHALL link to `/sync` (status dot/tooltip) with conflict detail, history/diff, and setup/join routes. `/sync` SHALL expose needs-you actions, machine cards, history, restore previews, pause/resume, remote settings and stop syncing. Secrets writes SHALL fail with `key_differs` when local and vault keys differ; no plaintext SHALL appear in DOM or agent prompts for holds.
