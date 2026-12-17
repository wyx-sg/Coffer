# Desktop App

## Requirements

### Requirement: Menu Bar First calm control center
`Coffer.app` SHALL run as a macOS Menu Bar app showing daemon/proxy health, today's raw token and cache-hit metrics, the Approval Inbox (Touch ID for `destructive` calls, new `secret://` bindings, and agent proposals), and 1-click terminal resume for recent remote sessions.

### Requirement: Six single-word destinations plus bottom Settings
The main window SHALL present exactly six single-word sidebar items (`Tools`, `Skills`, `Knowledge`, `Secrets`, `Providers`, `Channels`) plus `Settings` pinned at the bottom, paired with a `⌘K` command palette and native light/dark macOS themes.

### Requirement: First-run onboarding and read-only external-editor boundaries
An empty `Tools` view SHALL show a dismissible onboarding card for detected local agents (Claude Code, Codex, Gemini). Tools SHALL present test | LIVE toggles, risk badges, read-only TOML previews and external-editor handoff without embedded `<textarea>` TOML editors or form builders. Knowledge SHALL be an index with external open and link checks; Settings SHALL omit any embedded audit-log drawer.

### Requirement: UDS-only IPC with zero production TCP surface
`Coffer.app` SHALL proxy all WebView API requests to the local daemon exclusively over Unix Domain Socket through Tauri IPC, exposing zero TCP control-plane ports in release builds. `--e2e-tcp-port` SHALL compile only under the `e2e` Cargo feature and bind loopback only.

### Requirement: Deduplicated native health notifications
`Coffer.app` SHALL emit macOS system notifications from Rust with zero WebView notification permissions for daemon crashes, channel disconnects, pending Touch ID approvals, and external `POST /v1/notifications/system` alerts, notifying once per incident key and once on recovery.

### Requirement: Signed in-app updates, autostart, and clean uninstall
`Coffer.app` SHALL manage opt-in macOS LaunchAgent autostart, verify update archives against a compile-time public key before user-confirmed install (running `coffer doctor` and `work doctor` after upgrade), and support clean uninstall preserving `vault/` unless explicitly purged with Touch ID.
