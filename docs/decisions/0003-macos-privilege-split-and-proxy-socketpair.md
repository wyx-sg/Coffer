# ADR-0003: macOS Privilege Split and Anonymous `socketpair()` Proxy Injection

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

Axrel treats local AI coding agents (Claude Code, Codex, Antigravity, OpenCode) as **untrusted same-user processes** subject to prompt injection. If the `axrel` CLI, MCP shim, or LLM proxy held macOS Keychain entitlements or read decrypted secrets from disk/environment variables, a prompt-injected agent could invoke those binaries or inspect process files to exfiltrate the vault master key or upstream API keys. Similarly, exposing a TCP control plane or browser Web UI invites cross-origin and local-port abuse.

### Decision Drivers

- **Defense against same-UID compromise**: Traditional Unix file permissions (`0600`) protect against *other* OS users, not against a prompt-injected agent running as *your* UID.
- **Zero-copy proxy speed without Keychain sprawl**: `axrel-proxy` must parse untrusted HTTP/SSE traffic at full throughput without holding Keychain entitlements or touching plaintext keys on disk.
- **No lingering key holders**: If the daemon crashes or exits, no child process should survive holding decrypted API keys in memory.

## Decision

Physically split Axrel into a **Privileged Domain** and a **Zero-Keychain Domain**:

1. **Sole Keychain & Touch ID holder**: Only the signed, notarized `Axrel.app` main executable (GUI and `--daemon`, bundle ID `dev.axrel.desktop`, compiled with `axrel-infra/macos-privileged`) holds `keychain-access-groups` and calls `LAContext` Touch ID.
2. **Zero-Keychain sidecars & CLI**: `axrel` CLI, `axrel mcp-shim`, `axrel-proxy`, and external channel bridge subprocesses carry **zero Keychain entitlements** and never link `Security.framework` (verified in CI via `otool -L` and in release checks via `scripts/verify-macos-release.sh`). The CLI never exposes `approve` or `reject` commands.
3. **UDS-only control plane with three sockets & peer attestation**: The daemon listens exclusively on three Unix Domain Sockets inside a `0700` `~/.axrel/run/` directory — `agent.sock` (data plane, with compatibility `daemon.sock` symlink), `group.sock` (minimal group-chat isolated data plane), and `admin.sock` (control plane, default-denying unsigned writes in signed release builds) — enforcing same-UID (`getpeereid`) and bidirectional `Axrel.app` attestation via `LOCAL_PEERTOKEN` + `SecCodeCheckValidity` (see [ADR-0010](./0010-triple-uds-control-plane-and-bidirectional-peer-attestation.md)). Signed `--daemon` resolves the home directory via `getpwuid_r(getuid())` (never `$HOME`) and strips untrusted proxy/CA environment variables at startup.
4. **Anonymous `socketpair()` proxy injection & `kqueue` lifetime**: `Axrel.app --daemon` spawns `axrel-proxy` directly with an inherited anonymous `socketpair(AF_UNIX, SOCK_STREAM, 0)` descriptor (`FD_CLOEXEC` cleared only on the child control FD in `pre_exec`). Decrypted provider API keys flow solely as `ConfigSnapshot` frames over that private FD — never via disk, SQLite, CLI args, or environment variables. `axrel-proxy` registers a macOS `kqueue` (`EVFILT_PROC` / `NOTE_EXIT`) watch on `--parent-pid` and exits immediately if the daemon dies or the control FD closes.

## Alternatives Considered

- **Single privileged binary (CLI + daemon + proxy sharing one Keychain entitlement)**: Simpler packaging, but rejected because any prompt-injected agent able to spawn `axrel` would inherit Keychain access or trigger silent credential disclosure.
- **Pass decrypted provider API keys to `axrel-proxy` via environment variables or temp files (`0600`)**: Simpler cross-platform IPC, but rejected because `ps eww`, `/proc`, and `0600` files under `~/.axrel` are observable by same-UID processes or leak on crash; an inherited anonymous `socketpair()` FD keeps keys strictly in memory with zero filesystem footprint.
- **Run the LLM proxy inside the privileged daemon process**: Eliminates IPC framing, but rejected to keep untrusted HTTP/SSE parsing and upstream network I/O isolated from the Keychain-holding process.

## Consequences

- **Positive**: Prompt-injected agents invoking `axrel` or probing `~/.axrel` cannot access the Keychain item or forge Touch ID approvals; an orphaned `axrel-proxy` process cannot linger holding keys in memory after daemon exit.
- **Negative / Trade-off**: Local unsigned debug builds cannot run `SecCodeCheckValidity` peer checks and report `headless-passphrase` tier honestly rather than pretending to provide `macos-hardened` isolation; release packaging requires Developer ID signing, entitlements rendering, an embedded provisioning profile, and notarization.
- **Revisit Trigger**: Only if macOS introduces an even stricter out-of-process enclave/XPC privilege boundary that improves on `socketpair()` + `kqueue` without adding App Store sandboxing limits that break local agent config reconciliation.
