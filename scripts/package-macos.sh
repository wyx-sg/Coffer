#!/usr/bin/env bash
# Build, Developer ID sign, notarize, staple and verify Apple Silicon Coffer.app + DMG.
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
  return 0
}

run_in_desktop() {
  printf '+ (cd crates/coffer-desktop &&'
  printf ' %q' "$@"
  printf ')\n'
  if [[ "$DRY_RUN" -eq 0 ]]; then
    (cd "$ROOT/crates/coffer-desktop" && "$@")
  fi
}

if [[ "$DRY_RUN" -eq 1 ]]; then
  export APPLE_TEAM_ID="${APPLE_TEAM_ID:-TEAMID}"
  export APPLE_SIGNING_IDENTITY="${APPLE_SIGNING_IDENTITY:-Developer ID Application: Coffer}"
  export APPLE_ID="${APPLE_ID:-dry-run@example.com}"
  export APPLE_APP_PASSWORD="${APPLE_APP_PASSWORD:-dry-run-password}"
  export COFFER_UPDATER_PUBKEY="${COFFER_UPDATER_PUBKEY:-DRYRUN_UPDATER_PUBKEY}"
  export TAURI_SIGNING_PRIVATE_KEY="${TAURI_SIGNING_PRIVATE_KEY:-DRYRUN_SIGNING_KEY}"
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
if [[ -z "${COFFER_UPDATER_PUBKEY:-}" ]]; then
  echo "COFFER_UPDATER_PUBKEY is required (compile-time updater public key)" >&2
  exit 2
fi
if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]] && [[ -z "${TAURI_SIGNING_PRIVATE_KEY_PATH:-}" ]]; then
  echo "TAURI_SIGNING_PRIVATE_KEY or TAURI_SIGNING_PRIVATE_KEY_PATH is required to sign updater archives" >&2
  exit 2
fi
export COFFER_TEAM_ID="$APPLE_TEAM_ID"
export COFFER_UPDATER_PUBKEY
export MACOSX_DEPLOYMENT_TARGET="13.0"
if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "+ export MACOSX_DEPLOYMENT_TARGET=${MACOSX_DEPLOYMENT_TARGET}"
fi

VERSION="$(awk '/^\[workspace.package\]/{f=1} f && /^version = / {gsub(/"/,"",$3); print $3; exit}' Cargo.toml)"
if [[ -z "$VERSION" ]]; then
  echo "could not read workspace version from Cargo.toml" >&2
  exit 1
fi
TAURI_VERSION="$(python3 -c 'import json; print(json.load(open("crates/coffer-desktop/src-tauri/tauri.conf.json"))["version"])')"
if [[ "$VERSION" != "$TAURI_VERSION" ]]; then
  echo "version mismatch: Cargo.toml=$VERSION tauri.conf.json=$TAURI_VERSION" >&2
  exit 1
fi
UI_VERSION="$(python3 -c 'import json; print(json.load(open("crates/coffer-desktop/ui/package.json"))["version"])')"
if [[ "$VERSION" != "$UI_VERSION" ]]; then
  echo "version mismatch: Cargo.toml=$VERSION ui/package.json=$UI_VERSION" >&2
  exit 1
fi
if [[ "$DRY_RUN" -eq 0 && "$(uname -m)" != "arm64" ]]; then
  echo "Coffer releases support Apple Silicon (arm64) only; run on an Apple Silicon Mac" >&2
  exit 1
fi
TARGET="aarch64-apple-darwin"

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
run_in_desktop cargo tauri build --bundles app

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
run rm -f "$ZIP"
run ditto -c -k --keepParent "$APP" "$ZIP"

notary_submit() {
  local artifact="$1"
  if [[ -n "${NOTARYTOOL_KEYCHAIN_PROFILE:-}" ]]; then
    run xcrun notarytool submit "$artifact" --keychain-profile "$NOTARYTOOL_KEYCHAIN_PROFILE" --wait
  elif [[ "$DRY_RUN" -eq 1 ]]; then
    printf '+ xcrun notarytool submit %q --apple-id %q --password <redacted> --team-id %q --wait\n' \
      "$artifact" "$APPLE_ID" "$APPLE_TEAM_ID"
  else
    # Never route the password through run(): it echoes every argument.
    xcrun notarytool submit "$artifact" \
      --apple-id "$APPLE_ID" \
      --password "$APPLE_APP_PASSWORD" \
      --team-id "$APPLE_TEAM_ID" \
      --wait
  fi
}

notary_submit "$ZIP"
run xcrun stapler staple "$APP"
# Re-create the distributed ZIP from the stapled app so it validates offline too.
run rm -f "$ZIP"
run ditto -c -k --keepParent "$APP" "$ZIP"

run rm -rf "$STAGE"
run mkdir -p "$STAGE"
run cp -R "$APP" "$STAGE/Coffer.app"
run ln -s /Applications "$STAGE/Applications"
run hdiutil create -volname "Coffer" -srcfolder "$STAGE" -ov -format UDZO "$DMG"
run rm -rf "$STAGE"
run codesign --force --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$DMG"
notary_submit "$DMG"
run xcrun stapler staple "$DMG"

# Build the updater archive from the final stapled app, bind its signature to the
# release version, and generate the Tauri latest.json manifest.
UPDATE_ARCHIVE="$DIST/Coffer_${VERSION}_${TARGET}.app.tar.gz"
UPDATE_SIG="$UPDATE_ARCHIVE.sig"
run env COPYFILE_DISABLE=1 tar -czf "$UPDATE_ARCHIVE" -C "$(dirname "$APP")" "Coffer.app"
run cargo tauri signer sign --app-version "$VERSION" "$UPDATE_ARCHIVE"
if [[ "$DRY_RUN" -eq 0 ]]; then
  test -s "$UPDATE_SIG"
fi
UPDATER_URL="https://github.com/wyx-sg/Coffer/releases/download/v${VERSION}/$(basename "$UPDATE_ARCHIVE")"
run python3 scripts/generate_latest_json.py \
  --version "$VERSION" \
  --signature-file "$UPDATE_SIG" \
  --archive "$(basename "$UPDATE_ARCHIVE")" \
  --url "$UPDATER_URL" \
  --notes "Coffer ${VERSION}" \
  --output "$DIST/latest.json"

if [[ "$DRY_RUN" -eq 1 ]]; then
  scripts/verify-macos-release.sh --app "$APP" --dmg "$DMG" --team-id "$APPLE_TEAM_ID" --dry-run
  scripts/render-homebrew-cask.sh --version "$VERSION" --dmg "$DMG" --output "$DIST/Casks/coffer.rb" --dry-run
else
  scripts/verify-macos-release.sh --app "$APP" --dmg "$DMG" --team-id "$APPLE_TEAM_ID"
  scripts/render-homebrew-cask.sh --version "$VERSION" --dmg "$DMG" --output "$DIST/Casks/coffer.rb"
fi
if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "dry-run complete: no build, signing, notarization, or files were produced"
else
  echo "release artifacts: $ZIP $DMG $UPDATE_ARCHIVE $DIST/latest.json $DIST/Casks/coffer.rb"
fi
