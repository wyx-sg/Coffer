# Channels

## Requirements

### Requirement: Native Telegram outbound polling
Coffer SHALL support outbound long-polling Telegram bots natively in Rust to dispatch prompts to a local coding agent and deliver responses without exposing any inbound public port.

### Requirement: Generic external channel bridge protocol
Coffer SHALL expose a generic `ExternalChannelBridge` stdin/stdout NDJSON plugin protocol so users can attach private or custom IM adapters locally (running outside the `Coffer.app` bundle with zero Keychain entitlements) without adding proprietary integrations to the open-source core.

### Requirement: Native terminal session resume
Every agent run initiated through a remote channel SHALL record `(source, agent, native_session_id, cwd, title, updated_at)` in `runs.db`. `coffer resume` (and the Menu Bar recent-sessions list) SHALL hand off directly to the agent's native resume command (`claude --resume` / `codex resume`).
