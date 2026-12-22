# ADR-0009: Channels Isolation, External NDJSON Bridge, and Local Presence Boundary

- **Status**: Accepted
- **Date**: 2026-12-18

## Context

Coffer's Channels subsystem lets the user converse with local coding agents from chat platforms (Telegram, SeaTalk, or custom IM systems) and hand off sessions back to the native terminal via `coffer resume`. Two architectural tensions arise:

1. Enterprise IM SDKs (such as SeaTalk's WebSocket SDK) may require proprietary operator-supplied libraries or non-Rust runtimes that must not pollute Coffer's MIT-licensed core or inherit Keychain privileges.
2. Remote chat callbacks arrive over external messaging infrastructure. Allowing a remote chat button click to approve destructive tool calls, secret destination bindings, or policy downgrades would collapse Coffer's hardware-presence security boundary (`openspec/specs/secret-boundary/spec.md`).

## Decision

1. **Generic zero-Keychain `ExternalChannelBridge` NDJSON protocol**: Expose a minimal stdin/stdout NDJSON subprocess adapter (`crates/coffer-infra/src/channel_bridge.rs`) spawned with `env_clear()` plus a strict whitelist (`PATH=/usr/bin:/bin:/usr/sbin:/sbin`, `LANG=en_US.UTF-8`), `kill_on_drop(true)`, and zero Keychain entitlements. Any custom IM bridge can integrate locally without adding dependencies to Coffer core.
2. **Optional isolated SeaTalk crate**: Isolate SeaTalk into `crates/coffer-channel-seatalk` behind the optional Cargo feature `seatalk`, supervising a zero-Keychain `coffer-seatalk-bridge` WebSocket subprocess that loads the operator-supplied SDK out of process.
3. **Strict local presence boundary for approvals**: Remote chat channels **never** resolve Touch ID / hardware presence approvals (destructive tool calls, new secret destination bindings, secret reveals, key operations, or risk downgrades). Channel interactive card callbacks (`crates/coffer-infra/src/channel_engine/callbacks.rs`) are scoped strictly to paired-owner conversation controls (`model:<id>` selection and `held:go:<conv>` / `held:drop:<conv>` queue controls). High-risk approvals always resolve locally via Touch ID in signed `Coffer.app`.
4. **Group privacy isolation**: Channel turns enforce paired-owner gating for write actions, and group turns hard-exclude Knowledge collections marked private or `allow_group_chat: false`.

## Consequences

- **Positive**: Core workspace stays 100% MIT-licensed and free of proprietary IM SDKs; compromised or spoofed chat channels cannot bypass macOS Touch ID presence or exfiltrate private Knowledge collections into group chats.
- **Negative / Trade-off**: Users triggering a destructive action or unbound secret from a remote chat session must approve it on their Mac in `Coffer.app` rather than tapping an approval button inside Telegram or SeaTalk.
