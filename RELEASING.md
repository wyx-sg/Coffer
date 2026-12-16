# Releasing Coffer (`v1.0.0+`)

Coffer `v2` ships as MIT-licensed `v1.0.0+` from native Rust builds (zero PyInstaller).

## Release Artifacts

1. **macOS (`Coffer.app` + `.dmg`, Homebrew Cask `brew install --cask coffer`)**:
   - Signed with Developer ID Application + `embedded.provisionprofile` (`keychain-access-groups` scoped strictly to `Coffer.app`).
   - Notarized via `notarytool` and stapled.
   - Zero-Keychain-entitlement `coffer` CLI + `coffer-proxy` bundled alongside without Keychain entitlements.
2. **Cross-Platform Native CLI (`brew install coffer` / GitHub Releases)**:
   - `aarch64-apple-darwin`
   - `x86_64-apple-darwin`
   - `x86_64-unknown-linux-gnu`
   - `aarch64-unknown-linux-gnu`

## Pre-Release Checklist

1. `make verify` passes cleanly on macOS and Linux (including `cargo-deny` MIT license gate).
2. `crates/coffer-desktop` Rust Clippy + UI production build (`npm run build`) pass cleanly.
3. Black-box `python3 evals/rust_v2_eval.py` benchmark verified against the release binary.
4. No `#[cfg(feature = "e2e")]` or `--dev-http` endpoints are enabled in release binaries.
