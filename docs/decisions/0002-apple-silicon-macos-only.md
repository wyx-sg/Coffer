# ADR-0002: Official Releases Target macOS on Apple Silicon Only

- **Status**: Accepted
- **Date**: 2026-12-18

## Context

Axrel's core security model depends on OS-native hardware presence (`LAContext` Touch ID), Keychain access-group isolation (`keychain-access-groups`), signed peer attestation (`LOCAL_PEERTOKEN` + `SecCodeCheckValidity`), and notarized app bundle distribution (`Axrel.app` + `.dmg` + Homebrew Cask). Maintaining parity release pipelines, signing infrastructure, and desktop shells across Intel macOS (`x86_64`), Linux distributions, and Windows would multiply maintenance surface without strengthening the core workstation threat model.

### Decision Drivers

- **Hardware-backed trust over lowest-common-denominator security**: Shipping a weaker plaintext-file or password-prompt fallback just to check a "cross-platform" box violates Principle #2 (Capabilities, Never Keys) and Honest Security Tiers.
- **Focus engineering craft**: One native target lets a small team achieve Linear × OrbStack polish (native Menu Bar, notarized DMG, reproducible SBOMs, Apple Silicon `arm64` binaries).
- **Preserve architectural portability**: Even with a single release target, domain logic should never tangle with macOS FFI.

## Decision

Official releases (`Axrel.app`, `.dmg`, signed Tauri updater archives `latest.json`, Homebrew Cask, and standalone CLI tarballs) target **macOS on Apple Silicon (`aarch64-apple-darwin`, macOS 13.0 Ventura+)** exclusively:

- `packaging/homebrew/Casks/axrel.rb.template` declares `depends_on macos: ">= :ventura"` and `depends_on arch: :arm64`.
- `scripts/package-macos.sh`, `scripts/build-cli-artifacts.sh`, and `scripts/verify-macos-release.sh` fail closed on non-`arm64` hosts and publish `darwin-aarch64` assets only.
- `crates/axrel-desktop/src-tauri/tauri.conf.json` sets `minimumSystemVersion: "13.0"`.
- Platform-specific code (`#[cfg(target_os)]`) remains isolated to `crates/axrel-infra` and `crates/axrel-desktop` (enforced by `scripts/check_platform_cfg.py`) so core domain logic stays portable and easy to reason about, even though Intel macOS and Linux binaries are not built or supported.

## Alternatives Considered

- **Universal macOS (`arm64` + `x86_64`) + Linux/Windows cross-platform releases for `v1.0.0`**: Attractive for wider reach, but rejected because Linux lacks a uniform hardware-presence + signed-peer attestation equivalent to `LAContext` + Data Protection Keychain + `LOCAL_PEERTOKEN`, while Intel macOS is end-of-life and doubles release/notarization QA without serving the target Apple Silicon workstation audience.
- **Unsigned Homebrew formula building from source**: Attractive for quick CLI distribution, but rejected for `Axrel.app` because macOS Data Protection Keychain (`keychain-access-groups`) and `SecCodeCheckValidity` require Developer ID signing and an embedded provisioning profile; an unsigned build would silently downgrade security.

## Consequences

- **Positive**: Single high-craft native release target with hardware-backed Touch ID, Keychain isolation, `kqueue` parent-death monitoring, and fast `macos-latest` CI verification.
- **Negative / Trade-off**: Users on Intel Macs, Linux, or Windows cannot install official release binaries.
- **Revisit Trigger**: Open a platform-expansion ADR only if a target OS (e.g., Linux with systemd/TPM2/polkit + FIDO2 UV, or Windows Hello + DPAPI/AppContainer) can meet the same physical privilege split and non-bypassable presence bar without degrading macOS craft.
