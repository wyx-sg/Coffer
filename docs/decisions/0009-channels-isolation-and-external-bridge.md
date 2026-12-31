# ADR-0009: Channels Isolation, External NDJSON Bridge, and Local Presence Boundary

- **Status**: Accepted
- **Date**: 2026-12-18

## Context

Axrel's Channels subsystem lets the user converse with local coding agents from chat platforms (Telegram, SeaTalk, or custom IM systems) and hand off sessions back to the native terminal via `axrel resume`. Two architectural tensions arise:

1. Enterprise IM SDKs (such as SeaTalk's WebSocket SDK) may require proprietary operator-supplied libraries or non-Rust runtimes that must not pollute Axrel's MIT-licensed core or inherit Keychain privileges.
2. Remote chat callbacks arrive over external messaging infrastructure. Allowing a remote chat button click to approve destructive tool calls, secret destination bindings, or policy downgrades would collapse Axrel's hardware-presence security boundary (`openspec/specs/secret-boundary/spec.md`).

## Decision

1. **Generic zero-Keychain `ExternalChannelBridge` NDJSON protocol**: Expose a minimal stdin/stdout NDJSON subprocess adapter (`crates/axrel-infra/src/channel_bridge.rs`) spawned with `env_clear()` plus a strict whitelist (`PATH=/usr/bin:/bin:/usr/sbin:/sbin`, `LANG=en_US.UTF-8`), `kill_on_drop(true)`, and zero Keychain entitlements. Any custom IM bridge can integrate locally without adding dependencies to Axrel core.
2. **Optional isolated SeaTalk crate**: Isolate SeaTalk into `crates/axrel-channel-seatalk` behind the optional Cargo feature `seatalk`, supervising a zero-Keychain `axrel-seatalk-bridge` WebSocket subprocess that loads the operator-supplied SDK out of process.
3. **Strict local presence boundary for approvals**: Remote chat channels **never** resolve Touch ID / hardware presence approvals (destructive tool calls, new secret destination bindings, secret reveals, key operations, or risk downgrades). Channel interactive card callbacks (`crates/axrel-infra/src/channel_engine/callbacks.rs`) are scoped strictly to paired-owner conversation controls (`model:<id>` selection and `held:go:<conv>` / `held:drop:<conv>` queue controls). High-risk approvals always resolve locally via Touch ID in signed `Axrel.app`.
4. **Group privacy isolation**: Channel turns enforce paired-owner gating for write actions, and group turns hard-exclude Knowledge collections marked private or `allow_group_chat: false`.

## Alternatives Considered

- **Compile proprietary IM SDKs directly into `axrel-daemon`**: Lower IPC latency, but rejected because it would compromise Axrel's MIT license boundary ([ADR-0001](./0001-project-license-is-mit.md)) and grant third-party SDK code in-process access to Keychain and decrypted secrets.
- **Allow remote Telegram/SeaTalk interactive buttons to approve Touch ID requests**: Very convenient when away from the desk, but rejected deliberately because chat platforms are external untrusted networks (compromised bot token, hijacked chat account, or spoofed webhook) — giving up one-tap remote approval is a non-negotiable security trade-off to preserve the local hardware-presence boundary ([ADR-0003](./0003-macos-privilege-split-and-proxy-socketpair.md)).

## Consequences

- **Positive**: Core workspace stays 100% MIT-licensed and free of proprietary IM SDKs; compromised or spoofed chat channels cannot bypass macOS Touch ID presence or exfiltrate private Knowledge collections into group chats.
- **Negative / Trade-off**: Users triggering a destructive action or unbound secret from a remote chat session must approve it locally on their Mac in `Axrel.app` rather than tapping an approval button inside Telegram or SeaTalk.
- **Revisit Trigger**: Remote approval could only be reconsidered if backed by an independent hardware-bound cryptographic authenticator (e.g., FIDO2/WebAuthn resident key signed end-to-end against `target_digest` and verified by the daemon), never via chat platform callback payloads.
