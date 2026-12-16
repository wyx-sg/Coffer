# Desktop App

## Requirements

### Requirement: Menu Bar First calm control center
`Coffer.app` SHALL run as a macOS Menu Bar app showing daemon/proxy health, today's raw token and cache-hit metrics, the Approval Inbox (Touch ID for `destructive` calls, new `secret://` bindings, and agent proposals), and 1-click terminal resume for recent remote sessions.

### Requirement: Six single-word destinations plus bottom Settings
The main window SHALL present exactly six single-word sidebar items (`Tools`, `Skills`, `Knowledge`, `Secrets`, `Providers`, `Channels`) plus `Settings` pinned at the bottom, paired with a `⌘K` command palette and native light/dark macOS themes.

### Requirement: First-run onboarding and zero CRUD form bloat
An empty `Tools` view SHALL display a dismissible onboarding card to connect detected local agents (Claude Code, Codex, Gemini) in one click. Custom HTTP tools SHALL show environment toggles (`test | LIVE`), risk badges, and 1-click TOML editor handoff with inline syntax error reporting instead of multi-tab form builders.
