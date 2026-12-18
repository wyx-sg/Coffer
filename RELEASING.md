# Releasing Coffer (`v1.0.0+`)

Coffer `v2` ships as MIT-licensed `v1.0.0+` from native Rust builds (zero PyInstaller).

## Release Artifacts

1. **macOS (`Coffer.app` + `.dmg`, Homebrew Cask `brew install --cask coffer`)**:
   - Signed with Developer ID Application (`APPLE_SIGNING_IDENTITY`) and
     `keychain-access-groups` scoped strictly to `Coffer.app` from `APPLE_TEAM_ID`.
     Set `APPLE_PROVISIONING_PROFILE=/path/to/profile` to embed it as
     `Contents/embedded.provisionprofile` before signing.
   - Hardened runtime (`--options runtime`), notarized via `xcrun notarytool --wait`,
     stapled (`xcrun stapler staple`) on both the `.app` and `.dmg`.
   - Zero-Keychain-entitlement `coffer` CLI + `coffer-proxy` bundled alongside without
     Keychain entitlements; `otool -L` confirms the CLI does not link
     `Security.framework`.
2. **Cross-Platform Native CLI (`brew install coffer` / GitHub Releases)**:
   - `aarch64-apple-darwin`
   - `x86_64-apple-darwin`
   - `x86_64-unknown-linux-gnu`
   - `aarch64-unknown-linux-gnu`
   - Each tarball contains `coffer` and `coffer-proxy`; `dist/cli-artifacts.json`
     records target, asset name, version, sha256 and binaries.

## Build & Verification Commands

```bash
# Fast gates (required before commit)
make verify-fast
make verify-desktop
cargo build --bin coffer --features e2e --offline
uv run --project conformance pytest conformance -q --impl v2
python3 scripts/run_desktop_e2e.py

# Offline release-script smoke check (no credentials or build needed):
scripts/check-release-ops.sh

# macOS release: build + sign + notarize + staple + verify + render Cask
export APPLE_TEAM_ID="<TEAM_ID>"
export APPLE_SIGNING_IDENTITY="Developer ID Application: <Name> (<TEAM_ID>)"
# Either a stored notarytool profile:
export NOTARYTOOL_KEYCHAIN_PROFILE="coffer-notary"
# or Apple ID + app-specific password:
# export APPLE_ID="you@example.com"; export APPLE_APP_PASSWORD="xxxx-xxxx-xxxx-xxxx"
scripts/package-macos.sh

# Offline dry-run prints every command without signing/uploading:
scripts/package-macos.sh --dry-run

# Independently re-verify an existing app + DMG:
scripts/verify-macos-release.sh \
  --app target/release/bundle/macos/Coffer.app \
  --dmg dist/Coffer_<version>_aarch64-apple-darwin.dmg \
  --team-id "$APPLE_TEAM_ID"

# Homebrew Cask rendering (one or both architectures):
scripts/render-homebrew-cask.sh \
  --version <version> \
  --dmg aarch64-apple-darwin=dist/Coffer_<version>_aarch64-apple-darwin.dmg \
  --dmg x86_64-apple-darwin=dist/Coffer_<version>_x86_64-apple-darwin.dmg \
  --output dist/Casks/coffer.rb

# Four-target CLI tarballs + dist/cli-artifacts.json:
scripts/build-cli-artifacts.sh
# Check the target list/commands locally without compiling:
scripts/build-cli-artifacts.sh --dry-run
```

`scripts/package-macos.sh` requires `APPLE_TEAM_ID`, `APPLE_SIGNING_IDENTITY`, and
notarization credentials (`NOTARYTOOL_KEYCHAIN_PROFILE`, or
`APPLE_ID` + `APPLE_APP_PASSWORD`). It fails fast if any sidecar is missing or still a
placeholder, renders `@TEAM_ID@` in `crates/coffer-desktop/entitlements/coffer.entitlements`,
optionally embeds `APPLE_PROVISIONING_PROFILE`, signs/logs sidecars and app, verifies
entitlements + signatures, creates the DMG, notarizes and staples both app and DMG, runs
`scripts/verify-macos-release.sh`, and renders the Homebrew Cask for the host architecture.
Attach the `.zip`, `.dmg` and `dist/Casks/coffer.rb` to the GitHub Release; CLI tarballs
and `cli-artifacts.json` come from `scripts/build-cli-artifacts.sh`.

`scripts/check-release-ops.sh` runs only offline checks (bash syntax, `--dry-run` command
plans, Cask rendering with temporary DMGs, and the 4-target CLI plan). It does not build,
sign, notarize, publish a tap, or touch `~/.coffer`. In-app updates stay `not_configured`
unless release builds also set `COFFER_UPDATER_PUBKEY` and publish a signed `latest.json`
matching the release version; that signing/publication step is not automated by these
scripts.

## Pre-Release Checklist

1. `make verify` passes cleanly on macOS and Linux (including `cargo-deny` MIT license gate).
2. `crates/coffer-desktop` Rust Clippy + UI production build (`npm run build`) pass cleanly.
3. Black-box `python3 evals/rust_v2_eval.py` benchmark verified against the release binary.
4. No `#[cfg(feature = "e2e")]` or `--dev-http` endpoints are enabled in release binaries.
5. `scripts/package-macos.sh` succeeds with a real Developer ID identity and notarization;
   `scripts/verify-macos-release.sh` passes (codesign/spctl/stapler/DMG contents, rendered
   Team ID entitlement, zero Keychain entitlements on CLI/proxy, CLI has no
   `Security.framework` linkage); Homebrew Cask rendered from final DMG sha256.
6. `scripts/build-cli-artifacts.sh` produces all four tarballs and `dist/cli-artifacts.json`
   with matching sha256 values (run on macOS/Linux hosts with the corresponding Rust
   targets installed, or set `COFFER_CLI_TARGETS` for a host-specific subset).
7. Formal v1→v2 cutover is **never automatic**: follow
   [`docs/operations/v1-to-v2-cutover.md`](docs/operations/v1-to-v2-cutover.md) with
   explicit user confirmation after dry-run, backups and rollback rehearsal. No release
   step touches the real `~/.coffer`, v1 processes/LaunchAgent or host configs.

## Bundled CLI

`Coffer.app/Contents/MacOS/coffer` is the zero-Keychain-entitlement CLI shipped with the app; it talks to the signed daemon over UDS and never links the Keychain reader. Standalone CLI tarballs (above) remain separate release assets for Linux and CLI-only macOS installs.
