# Releasing Axrel (`v1.0.0+`)

Axrel `v2` ships as MIT-licensed `v1.0.0+` from native Rust builds (zero PyInstaller).

## Release Artifacts

Official releases target **macOS on Apple Silicon (`arm64`) only** — no Intel macOS or Linux artifacts.

1. **macOS (`Axrel.app` + `.dmg`, Homebrew Cask `brew install --cask wyx-sg/tap/axrel`)**:
   - Signed with Developer ID Application (`APPLE_SIGNING_IDENTITY`) and
     `keychain-access-groups` scoped strictly to `Axrel.app` from `APPLE_TEAM_ID`.
     Set `APPLE_PROVISIONING_PROFILE=/path/to/profile` to embed it as
     `Contents/embedded.provisionprofile` before signing.
   - Hardened runtime (`--options runtime`), notarized via `xcrun notarytool --wait`,
     stapled (`xcrun stapler staple`) on both the `.app` and `.dmg`.
   - Zero-Keychain-entitlement `axrel` CLI + `axrel-proxy` bundled alongside without
     Keychain entitlements; `otool -L` confirms the CLI does not link
     `Security.framework`.
   - Signed updater archive `Axrel_<version>_aarch64-apple-darwin.app.tar.gz` + `.sig`
     and `latest.json` (`darwin-aarch64` only) for in-app updates; the Tauri updater
     signature binds the release version in its trusted comment (`--app-version`) and
     `requireSignedVersion` rejects mismatched manifests.
2. **Apple Silicon macOS CLI (`GitHub Releases`)**:
   - `aarch64-apple-darwin` only.
   - The tarball contains `axrel`, `axrel-proxy`, and shell completions (`completions/_axrel`, `completions/axrel.bash`, `completions/axrel.fish`); `dist/cli-artifacts.json`
     records target, asset name, version, sha256 and binaries.
3. **Supply-Chain Provenance & SBOM (`GitHub Releases`)**:
   - `.github/workflows/release.yml` generates signed SLSA build provenance attestations (`actions/attest-build-provenance`) for the DMG, ZIP, updater archive, and CLI tarball.
   - CycloneDX 1.5 JSON SBOMs (`axrel_<version>_sbom-rust.cdx.json` via `cargo-cyclonedx` and `axrel_<version>_sbom-ui.cdx.json` from `package-lock.json`) are attached to every GitHub Release.

## Build & Verification Commands

```bash
# Fast gates (required before commit)
make verify-fast
make verify-desktop
cargo build --bin axrel --features e2e --offline
uv run --project conformance pytest conformance -q --impl v2
python3 scripts/run_desktop_e2e.py

# Offline release-script smoke check (no credentials or build needed):
scripts/check-release-ops.sh

# Generate updater signing keys once (keep the private key out of git):
# cargo tauri signer generate --write-keys "$HOME/.tauri/axrel-updater.key" --password "<password>"
# Export the public key into AXREL_UPDATER_PUBKEY and the private key through
# TAURI_SIGNING_PRIVATE_KEY (or TAURI_SIGNING_PRIVATE_KEY_PATH) + optional
# TAURI_SIGNING_PRIVATE_KEY_PASSWORD.

# macOS release: build + sign + notarize + staple + verify + render Cask + updater archive/latest.json
export APPLE_TEAM_ID="<TEAM_ID>"
export APPLE_SIGNING_IDENTITY="Developer ID Application: <Name> (<TEAM_ID>)"
export AXREL_UPDATER_PUBKEY="<base64 public key>"
export TAURI_SIGNING_PRIVATE_KEY_PATH="$HOME/.tauri/axrel-updater.key"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD="<password>"
# Either a stored notarytool profile:
export NOTARYTOOL_KEYCHAIN_PROFILE="axrel-notary"
# or Apple ID + app-specific password:
# export APPLE_ID="you@example.com"; export APPLE_APP_PASSWORD="xxxx-xxxx-xxxx-xxxx"
scripts/package-macos.sh

# Offline dry-run prints every command without signing/uploading:
scripts/package-macos.sh --dry-run

# Independently re-verify an existing app + DMG:
scripts/verify-macos-release.sh \
  --app target/release/bundle/macos/Axrel.app \
  --dmg dist/Axrel_<version>_aarch64-apple-darwin.dmg \
  --team-id "$APPLE_TEAM_ID"

# Homebrew Cask rendering (Apple Silicon only):
scripts/render-homebrew-cask.sh \
  --version <version> \
  --dmg dist/Axrel_<version>_aarch64-apple-darwin.dmg \
  --output dist/Casks/axrel.rb

# Apple Silicon CLI tarball + dist/cli-artifacts.json:
AXREL_UPDATER_PUBKEY="<base64 public key>" scripts/build-cli-artifacts.sh
# Check the target/commands locally without compiling:
scripts/build-cli-artifacts.sh --dry-run

# Publish all GitHub Release assets, then optionally update the Homebrew tap:
scripts/publish-github-release.sh --version <version> --tag v<version> --dist dist
GH_TOKEN="<tap-token>" scripts/publish-homebrew-cask.sh \
  --version <version> --cask dist/Casks/axrel.rb --tap-repo wyx-sg/homebrew-tap

# Post-release acceptance (downloads assets from the published release and verifies them):
python3 scripts/verify_published_release.py \
  --version <version> --tag v<version> --team-id "$APPLE_TEAM_ID"

# Verify SLSA build provenance attestations for downloaded release artifacts:
gh attestation verify Axrel_<version>_aarch64-apple-darwin.dmg --owner wyx-sg
gh attestation verify Axrel_<version>_aarch64-apple-darwin.zip --owner wyx-sg
gh attestation verify Axrel_<version>_aarch64-apple-darwin.app.tar.gz --owner wyx-sg
gh attestation verify axrel_<version>_aarch64-apple-darwin.tar.gz --owner wyx-sg

# Generate CycloneDX SBOMs locally (Rust + Desktop UI):
scripts/generate-sbom.sh --version <version> --dist dist
```

`scripts/package-macos.sh` requires `APPLE_TEAM_ID`, `APPLE_SIGNING_IDENTITY`, notarization
credentials (`NOTARYTOOL_KEYCHAIN_PROFILE`, or `APPLE_ID` + `APPLE_APP_PASSWORD`),
`AXREL_UPDATER_PUBKEY`, and `TAURI_SIGNING_PRIVATE_KEY` or `TAURI_SIGNING_PRIVATE_KEY_PATH`.
It fails fast if any sidecar is missing or still a placeholder, renders `@TEAM_ID@` in
`crates/axrel-desktop/entitlements/axrel.entitlements`, optionally embeds
`APPLE_PROVISIONING_PROFILE`, signs/logs sidecars and app, verifies entitlements +
signatures, creates and notarizes/staples the DMG and app, builds the updater archive from
the final stapled app, signs it with the version-bound Tauri signature, generates
`dist/latest.json`, verifies app + DMG, and renders the Apple Silicon Homebrew Cask. It
refuses real releases on non-arm64 macOS and rejects `Cargo.toml` / `tauri.conf.json`
version mismatches.

`scripts/publish-github-release.sh` uploads the DMG, ZIP, updater archive, `latest.json`,
CLI tarball, `cli-artifacts.json`, and `axrel.rb` to GitHub Releases (or creates the
release with `--latest`; pass `--prerelease` only when you do not want the updater endpoint
to point at it). `scripts/publish-homebrew-cask.sh` clones the tap with `gh`, validates the
rendered Cask, commits and pushes `Casks/axrel.rb`. `scripts/verify_published_release.py`
downloads the published assets and validates `latest.json`, version-bound signature,
CLI manifest/checksum/tarball, Cask checksum, updater archive structure, and (unless
`--skip-macos-verify`) codesign/notarization/DMG contents via `verify-macos-release.sh`.

`scripts/check-release-ops.sh` runs only offline checks (bash/Python syntax, `--dry-run`
command plans, manifest generation, Cask rendering, publication dry-runs, and a synthetic
post-release verifier fixture). It does not build, sign, notarize, publish a tap, or touch
`~/.axrel`.

## Automated Release Workflow

`.github/workflows/release.yml` is a manual `workflow_dispatch` workflow with a protected
`release` environment:

- Validates the input `version` against `Cargo.toml`, `tauri.conf.json`, and `crates/axrel-desktop/ui/package.json`.
- Runs `make verify` (fmt, clippy, spec/doc/cfg/size/hygiene gates, unit tests, and `cargo-deny`), then runs `scripts/package-macos.sh`, builds/signs/notarizes the Apple Silicon CLI tarball (`scripts/build-cli-artifacts.sh`), generates CycloneDX SBOMs (`scripts/generate-sbom.sh`), attests SLSA provenance, publishes GitHub Release assets, optionally publishes the Homebrew Cask, and runs `scripts/verify_published_release.py` (strict Ed25519 signature + CLI codesign + SBOM verification) in a post-release acceptance job.
- Required secrets: `APPLE_TEAM_ID`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`,
  `APPLE_APP_PASSWORD`, `AXREL_UPDATER_PUBKEY`, `TAURI_SIGNING_PRIVATE_KEY`,
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (if set on the key), and `HOMEBREW_TAP_TOKEN`
  (write access to `wyx-sg/homebrew-tap`).
- Optional secrets: `APPLE_CERTIFICATE_BASE64` + `APPLE_CERTIFICATE_PASSWORD` (import a
  Developer ID certificate into a temporary keychain on a hosted runner) and
  `APPLE_PROVISIONING_PROFILE_BASE64` (embed a provisioning profile).
- Optional repository variable `AXREL_RELEASE_RUNNER` overrides the default
  `macos-latest` (which is Apple Silicon); real releases still fail closed on non-arm64
  runners.

## Continuous Verification (CI)

`.github/workflows/ci.yml` runs on every push/PR to `v2` on `macos-latest`:

- `make verify-fast`, `macos-privileged` (`macos_native`) + `seatalk` + `--no-default-features` matrix checks, `python3 scripts/check_i18n.py`, `python3 scripts/check_ui_hygiene.py`, and `scripts/check-release-ops.sh`
- `cargo deny check` (license/advisory gate)
- ToolSearch eval (`python3 evals/rust_v2_eval.py`) and strict conformance suite (`uv run --project conformance pytest conformance -q --impl v2 --strict-capabilities`)
- Release dual-socket & zero-`Security.framework` smoke (`scripts/smoke-release-dual-socket.sh`)
- `make verify-desktop` (including `npm audit --omit=dev --audit-level=high`) and `make verify-e2e` (Playwright desktop checks)

## Pre-Release Checklist

1. `make verify` passes cleanly on Apple Silicon macOS (including `cargo-deny` MIT license gate).
2. `crates/axrel-desktop` Rust Clippy + UI production build (`npm run build`) pass cleanly.
3. Black-box `python3 evals/rust_v2_eval.py` benchmark verified against the release binary.
4. No `#[cfg(feature = "e2e")]` or `--dev-http` endpoints are enabled in release binaries.
5. `scripts/package-macos.sh` succeeds with a real Developer ID identity, notarization,
   and updater signing keys; `scripts/verify-macos-release.sh` passes (codesign/spctl/
   stapler/DMG contents, rendered Team ID entitlement, Apple Silicon arm64 binary, zero
   Keychain entitlements on CLI/proxy, CLI has no `Security.framework` linkage);
   `dist/latest.json` binds the release version in the signature and references the
   updater archive; Homebrew Cask rendered from final DMG sha256 with
   `depends_on arch: :arm64`.
6. `scripts/build-cli-artifacts.sh` produces the `aarch64-apple-darwin` tarball and
   `dist/cli-artifacts.json` with matching sha256 values on an Apple Silicon host.
7. `scripts/publish-github-release.sh` uploads all assets and
   `scripts/verify_published_release.py` passes for the published tag; optionally
   `scripts/publish-homebrew-cask.sh` updates the tap (or run `release.yml` to do both).
8. Formal v1→v2 cutover is **never automatic**: follow
   [`docs/operations/v1-to-v2-cutover.md`](docs/operations/v1-to-v2-cutover.md) with
   explicit user confirmation after dry-run, backups and rollback rehearsal. No release
   step touches the real `~/.axrel`, v1 processes/LaunchAgent or host configs.

## Bundled CLI

`Axrel.app/Contents/MacOS/axrel` is the zero-Keychain-entitlement CLI shipped with the app; it talks to the signed daemon over UDS and never links the Keychain reader. The standalone CLI tarball (above) remains a separate Apple Silicon macOS release asset for CLI-only installs.
