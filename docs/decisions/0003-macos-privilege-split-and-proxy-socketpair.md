# ADR-0003: macOS Privilege Split and Anonymous `socketpair()` Proxy Injection

- **Status**: Accepted
- **Date**: 2026-12-16

## Context

Axrel treats local AI coding agents (Claude Code, Codex, Antigravity, OpenCode) as **untrusted same-user processes** subject to prompt injection. If the `axrel` CLI, MCP shim, or LLM proxy held macOS Keychain entitlements or read decrypted secrets from disk/environment variables, a prompt-injected agent could invoke those binaries or inspect process files to exfiltrate the vault master key or upstream API keys. Similarly, exposing a TCP control plane or browser Web UI invites cross-origin and local-port abuse.

## Decision

Physically split Axrel into a **Privileged Domain** and a **Zero-Keychain Domain**:

1. **Sole Keychain & Touch ID holder**: Only the signed, notarized `Axrel.app` main executable (GUI and `--daemon`, bundle ID `dev.axrel.desktop`, compiled with `axrel-infra/macos-privileged`) holds `keychain-access-groups` and calls `LAContext` Touch ID.
2. **Zero-Keychain sidecars & CLI**: `axrel` CLI, `axrel mcp-shim`, `axrel-proxy`, and external channel bridge subprocesses carry **zero Keychain entitlements** and never link `Security.framework` (verified in CI via `otool -L` and in release checks via `scripts/verify-macos-release.sh`). The CLI never exposes `approve` or `reject` commands.
3. **UDS-only control plane with three sockets & peer attestation**: The daemon listens exclusively on three Unix Domain Sockets inside a `0700` `~/.axrel/run/` directory — `agent.sock` (data plane, with compatibility `daemon.sock` symlink), `group.sock` (minimal group-chat isolated data plane), and `admin.sock` (control plane, default-denying unsigned writes in signed release builds) — enforcing same-UID (`getpeereid`) and bidirectional `Axrel.app` attestation via `LOCAL_PEERTOKEN` + `SecCodeCheckValidity`. Signed `--daemon` resolves the home directory via `getpwuid_r(getuid())` (never `$HOME`) and strips untrusted proxy/CA environment variables at startup.
4. **Anonymous `socketpair()` proxy injection & `kqueue` lifetime**: `Axrel.app --daemon` spawns `axrel-proxy` directly with an inherited anonymous `socketpair(AF_UNIX, SOCK_STREAM, 0)` descriptor (`FD_CLOEXEC` cleared only on the child control FD in `pre_exec`). Decrypted provider API keys flow solely as `ConfigSnapshot` frames over that private FD — never via disk, SQLite, CLI args, or environment variables. `axrel-proxy` registers a macOS `kqueue` (`EVFILT_PROC` / `NOTE_EXIT`) watch on `--parent-pid` and exits immediately if the daemon dies or the control FD closes.

## Consequences

- **Positive**: Prompt-injected agents invoking `axrel` or probing `~/.axrel` cannot access the Keychain item or forge Touch ID approvals; an orphaned `axrel-proxy` process cannot linger holding keys in memory after daemon exit.
- **Negative / Trade-off**: Local unsigned debug builds cannot run `SecCodeCheckValidity` peer checks and report `headless-passphrase` tier honestly rather than pretending to provide `macos-hardened` isolation; release packaging requires Developer ID signing, entitlements rendering, and notarization.
