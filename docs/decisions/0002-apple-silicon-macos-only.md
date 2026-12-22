# ADR-0002: Official Releases Target macOS on Apple Silicon Only

- **Status**: Accepted
- **Date**: 2026-12-18

## Context

Coffer's core security model depends on OS-native hardware presence (`LAContext` Touch ID), Keychain access-group isolation (`keychain-access-groups`), signed peer attestation (`LOCAL_PEERTOKEN` + `SecCodeCheckValidity`), and notarized app bundle distribution (`Coffer.app` + `.dmg` + Homebrew Cask). Maintaining parity release pipelines, signing infrastructure, and desktop shells across Intel macOS (`x86_64`), Linux distributions, and Windows would multiply maintenance surface without strengthening the core workstation threat model.

## Decision

Official releases (`Coffer.app`, `.dmg`, signed Tauri updater archives `latest.json`, Homebrew Cask, and standalone CLI tarballs) target **macOS on Apple Silicon (`aarch64-apple-darwin`, macOS 13.0 Ventura+)** exclusively:

- `packaging/homebrew/Casks/coffer.rb.template` declares `depends_on macos: ">= :ventura"` and `depends_on arch: :arm64`.
- `scripts/package-macos.sh`, `scripts/build-cli-artifacts.sh`, and `scripts/verify-macos-release.sh` fail closed on non-`arm64` hosts and publish `darwin-aarch64` assets only.
- `crates/coffer-desktop/src-tauri/tauri.conf.json` sets `minimumSystemVersion: "13.0"`.
- Platform-specific code (`#[cfg(target_os)]`) remains isolated to `crates/coffer-infra` and `crates/coffer-desktop` (enforced by `scripts/check_platform_cfg.py`) so core domain logic stays portable and easy to reason about, even though Intel macOS and Linux binaries are not built or supported.

## Consequences

- **Positive**: Single high-craft native release target with hardware-backed Touch ID, Keychain isolation, `kqueue` parent-death monitoring, and fast `macos-latest` CI verification.
- **Negative / Trade-off**: Users on Intel Macs, Linux, or Windows cannot install official release binaries; any future platform expansion will require its own ADR defining an equivalent hardware-presence and credential-isolation boundary.
