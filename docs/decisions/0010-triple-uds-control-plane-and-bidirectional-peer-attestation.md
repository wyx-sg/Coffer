# ADR-0010: Triple-Socket UDS Control Plane and Bidirectional Peer Attestation

- **Status**: Accepted
- **Date**: 2027-01-01

## Context

Axrel's daemon serves three distinct callers running under the **same macOS user account (UID)**:

1. **Untrusted local AI coding agents** (`Claude Code`, `Codex`, `Antigravity`, `OpenCode`, and `axrel mcp-shim`) executing tool searches, tool calls, and knowledge lookups.
2. **Group-chat agent turns** triggered from remote chat channels (`Telegram`, `SeaTalk`, external bridges), where other participants' prompts must never access private Knowledge collections, resolve secrets, or trigger write/destructive tools.
3. **Privileged local administration** from the signed `Axrel.app` GUI (secret CRUD/reveal, approval resolution, policy changes, sync/pairing mutations, key rotation, daemon shutdown).

Because all three share the same Unix UID, standard filesystem ownership (`0600`) or same-UID checks alone cannot distinguish a prompt-injected agent from the signed `Axrel.app` GUI, nor can HTTP headers be trusted to enforce group-turn isolation.

## Decision

1. **Three physical Unix Domain Sockets inside a `0700` directory (`~/.axrel/run/`)**:
   - `agent.sock` (plus compatibility symlink `daemon.sock`): unprivileged agent data plane (`/v1/status`, `/v1/tools/*`, `/v1/knowledge/*`, `/v1/approvals` create/list/wait/verify, `/v1/secrets/resolve` with scoped TTL bindings, read-only diagnostics). Physically omits all admin mutation routes.
   - `group.sock`: connection-level isolated router for group-chat turns (`GroupSocketContext { group_turn: true }`). Physically omits `/v1/secrets/resolve`, `/v1/proxy/token`, `/v1/audit`, `/v1/logs/*`, `/v1/usage`, `/v1/events`, `/v1/sessions`, and approval creation, and enforces read-only tool calls and private-collection exclusion regardless of caller headers.
   - `admin.sock`: privileged control plane mounted with `admin_peer_guard`. In signed `--release` builds, every non-`GET`/`HEAD` request (plus active provider health refresh probes) is **default-denied** unless the peer passes cryptographic code-signing attestation. Read-only `GET`/`HEAD` queries remain accessible to the zero-Keychain `axrel` CLI.
2. **Bidirectional `LOCAL_PEERTOKEN` + `SecCodeCheckValidity` attestation**:
   - On macOS signed builds (`macos-privileged` + `AXREL_TEAM_ID`), `admin.sock` extracts the peer's kernel-authenticated `audit_token_t` via `LOCAL_PEERTOKEN` (`getsockopt`), validates `anchor apple generic and identifier "dev.axrel.desktop" and certificate leaf[subject.OU] = "<TEAM_ID>"`, and requires hardened runtime (`CS_RUNTIME`) while rejecting debugged processes (`CS_DEBUGGED`).
   - `Axrel.app` verifies the daemon peer with the same check before sending sensitive requests so a rogue local process squatting on a socket path cannot impersonate the daemon.
3. **Zero TCP control plane in release builds**: `--e2e-tcp-port` compiles only under `#[cfg(feature = "e2e")]`; release binaries never open a TCP control port.

## Alternatives Considered

- **Single localhost HTTP server (`127.0.0.1`) with bearer token file**: Rejected because any same-UID agent can read a bearer token file on disk, and localhost HTTP expands browser DNS-rebinding/CSRF attack surface.
- **Single UDS socket relying on HTTP headers (`x-axrel-group`, `x-axrel-role`)**: Rejected because prompt-injected same-UID agents control HTTP headers completely and could strip or forge role headers. Physical router separation makes privilege escalation structurally impossible at the Axum routing layer.
- **PID-based peer verification (`LOCAL_PEERPID` / `SO_PEERCRED` + `proc_pidpath`)**: Rejected because PIDs are subject to reuse races (TOCTOU) and `proc_pidpath` does not prove code signature integrity or hardened runtime status. Kernel-issued `audit_token_t` (`LOCAL_PEERTOKEN`) eliminates PID-reuse races and binds directly to `SecCodeCopyGuestWithAttributes`.
- **Single `agent.sock` + `admin.sock` without `group.sock`**: Rejected because group-chat subprocesses (`claude`/`codex` spawned for a group turn) could omit turn-token headers if they connect directly to `agent.sock`; routing group turns exclusively to `group.sock` enforces isolation at the socket descriptor level.

## Consequences

- **Positive**: Same-UID prompt-injected agents cannot reach admin mutations, forge group-turn status, or impersonate `Axrel.app`; read-only CLI ergonomics stay intact without giving the CLI Keychain privileges.
- **Negative / Trade-off**: Mutating control-plane commands in signed release builds must flow through `Axrel.app` rather than the unsigned `axrel` CLI (debug builds relax signed-peer enforcement unless `AXREL_REQUIRE_SIGNED_PEER=1` is set for testing).
- **Revisit Trigger**: Only if a future signed CLI binary receives an explicit Apple-signed interactive presence flow distinct from agent-spawnable CLI commands, without weakening same-UID isolation.
