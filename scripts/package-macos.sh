#!/usr/bin/env bash
# Build, Developer ID sign, notarize, staple and verify Coffer.app + DMG.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

DRY_RUN=0
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    *)
      echo "usage: scripts/package-macos.sh [--dry-run]" >&2
      exit 2
      ;;
  esac
done

run() {
  printf '+'
  printf ' %q' "$@"
  printf '\n'
  if [[ "$DRY_RUN" -eq 0 ]]; then
    "$@"
  fi
}

if [[ "$DRY_RUN" -eq 1 ]]; then
  export APPLE_TEAM_ID="${APPLE_TEAM_ID:-TEAMID}"
  export APPLE_SIGNING_IDENTITY="${APPLE_SIGNING_IDENTITY:-Developer ID Application: Coffer}"
  export APPLE_ID="${APPLE_ID:-dry-run@example.com}"
  export APPLE_APP_PASSWORD="${APPLE_APP_PASSWORD:-dry-run-password}"
fi
if [[ -n "${APPLE_PROVISIONING_PROFILE:-}" && "$DRY_RUN" -eq 0 && ! -f "$APPLE_PROVISIONING_PROFILE" ]]; then
  echo "APPLE_PROVISIONING_PROFILE does not exist: $APPLE_PROVISIONING_PROFILE" >&2
  exit 2
fi

if [[ -z "${APPLE_TEAM_ID:-}" ]]; then
  echo "APPLE_TEAM_ID is required (Apple Developer Team ID used for keychain-access-groups)" >&2
  exit 2
fi
if [[ -z "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  echo "APPLE_SIGNING_IDENTITY is required (Developer ID Application identity)" >&2
  exit 2
fi
if [[ -z "${NOTARYTOOL_KEYCHAIN_PROFILE:-}" ]] && [[ -z "${APPLE_ID:-}" || -z "${APPLE_APP_PASSWORD:-}" ]]; then
  echo "notarization credentials required: set NOTARYTOOL_KEYCHAIN_PROFILE, or APPLE_ID + APPLE_APP_PASSWORD" >&2
  exit 2
fi
export COFFER_TEAM_ID="$APPLE_TEAM_ID"

VERSION="$(awk '/^\[workspace.package\]/{f=1} f && /^version = / {gsub(/"/,"",$3); print $3; exit}' Cargo.toml)"
if [[ -z "$VERSION" ]]; then
  echo "could not read workspace version from Cargo.toml" >&2
  exit 1
fi
ARCH="$(uname -m)"
case "$ARCH" in
  arm64) TARGET="aarch64-apple-darwin" ;;
  x86_64) TARGET="x86_64-apple-darwin" ;;
  *)
    echo "unsupported macOS architecture: $ARCH" >&2
    exit 1
    ;;
esac

APP="target/release/bundle/macos/Coffer.app"
ENTITLEMENTS="crates/coffer-desktop/entitlements/coffer.entitlements"
DIST="$ROOT/dist"
DMG="$DIST/Coffer_${VERSION}_${TARGET}.dmg"
ZIP="$DIST/Coffer_${VERSION}_${TARGET}.zip"
STAGE="${TMPDIR:-/tmp}/coffer-dmg-stage-$$"

cleanup() {
  rm -rf "$STAGE"
}
trap cleanup EXIT

run cargo build --release --locked -p coffer-proxy --bin coffer-proxy
run cargo build --release --locked -p coffer-cli --bin coffer
run npm --prefix crates/coffer-desktop/ui run build
if ! cargo tauri --version >/dev/null 2>&1; then
  if [[ "$DRY_RUN" -eq 0 ]]; then
    echo "cargo-tauri not found; install with: cargo install tauri-cli --version '^2'" >&2
    exit 2
  fi
fi
run cargo tauri build --bundles app

if [[ "$DRY_RUN" -eq 0 ]]; then
  test -d "$APP"
  test -f "$ENTITLEMENTS"
  ! grep -q "@TEAM_ID@" "$ENTITLEMENTS"
fi
if [[ -n "${APPLE_PROVISIONING_PROFILE:-}" ]]; then
  run cp "$APPLE_PROVISIONING_PROFILE" "$APP/Contents/embedded.provisionprofile"
fi

# Sign sidecars explicitly (no entitlements -> zero Keychain access) then the app.
run codesign --force --timestamp --options runtime --sign "$APPLE_SIGNING_IDENTITY" "$APP/Contents/MacOS/coffer-proxy"
run codesign --force --timestamp --options runtime --sign "$APPLE_SIGNING_IDENTITY" "$APP/Contents/MacOS/coffer"
run codesign --force --timestamp --options runtime --entitlements "$ENTITLEMENTS" --sign "$APPLE_SIGNING_IDENTITY" "$APP"

run mkdir -p "$DIST"
run ditto -c -k --keepParent "$APP" "$ZIP"

notary_submit() {
  local artifact="$1"
  if [[ -n "${NOTARYTOOL_KEYCHAIN_PROFILE:-}" ]]; then
    run xcrun notarytool submit "$artifact" --keychain-profile "$NOTARYTOOL_KEYCHAIN_PROFILE" --wait
  else
    run xcrun notarytool submit "$artifact" --apple-id "$APPLE_ID" --password "$APPLE_APP_PASSWORD" --team-id "$APPLE_TEAM_ID" --wait
  fi
}

notary_submit "$ZIP"
run xcrun stapler staple "$APP"

run rm -rf "$STAGE"
run mkdir -p "$STAGE"
run cp -R "$APP" "$STAGE/Coffer.app"
run ln -s /Applications "$STAGE/Applications"
run hdiutil create -volname "Coffer" -srcfolder "$STAGE" -ov -format UDZO "$DMG"
run rm -rf "$STAGE"
run codesign --force --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$DMG"
notary_submit "$DMG"
run xcrun stapler staple "$DMG"

if [[ "$DRY_RUN" -eq 1 ]]; then
  scripts/verify-macos-release.sh --app "$APP" --dmg "$DMG" --team-id "$APPLE_TEAM_ID" --dry-run
  scripts/render-homebrew-cask.sh --version "$VERSION" --dmg "${TARGET}=${DMG}" --output "$DIST/Casks/coffer.rb" --dry-run
else
  scripts/verify-macos-release.sh --app "$APP" --dmg "$DMG" --team-id "$APPLE_TEAM_ID"
  scripts/render-homebrew-cask.sh --version "$VERSION" --dmg "${TARGET}=${DMG}" --output "$DIST/Casks/coffer.rb"
fi
if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "dry-run complete: no build, signing, notarization, or files were produced"
else
  echo "release artifacts: $ZIP $DMG $DIST/Casks/coffer.rb"
fi
