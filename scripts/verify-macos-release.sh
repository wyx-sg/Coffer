#!/usr/bin/env bash
# Verify a signed + notarized Axrel.app and DMG (signatures, entitlements, stapling, DMG contents).
set -euo pipefail

APP=""
DMG=""
TEAM_ID=""
DRY_RUN=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --app) APP="${2:-}"; shift 2 ;;
    --dmg) DMG="${2:-}"; shift 2 ;;
    --team-id) TEAM_ID="${2:-}"; shift 2 ;;
    --dry-run) DRY_RUN=1; shift ;;
    *)
      echo "usage: scripts/verify-macos-release.sh --app <Axrel.app> --dmg <Axrel.dmg> --team-id <TEAM_ID> [--dry-run]" >&2
      exit 2
      ;;
  esac
done

if [[ -z "$APP" || -z "$DMG" || -z "$TEAM_ID" ]]; then
  echo "usage: scripts/verify-macos-release.sh --app <Axrel.app> --dmg <Axrel.dmg> --team-id <TEAM_ID> [--dry-run]" >&2
  exit 2
fi

run() {
  printf '+'
  printf ' %q' "$@"
  printf '\n'
  if [[ "$DRY_RUN" -eq 0 ]]; then
    "$@"
  fi
}

MAX_MINOS="13.0"
verify_minos() {
  local binary="$1"
  printf '+ otool -l %q # LC_BUILD_VERSION minos <= %s\n' "$binary" "$MAX_MINOS"
  if [[ "$DRY_RUN" -eq 1 ]]; then
    return 0
  fi
  local minos
  minos="$(otool -l "$binary" | awk '/cmd LC_BUILD_VERSION/{f=1} f && $1=="minos"{print $2; exit}')"
  if [[ -z "$minos" ]]; then
    echo "missing LC_BUILD_VERSION minos in $binary" >&2
    exit 1
  fi
  python3 - "$binary" "$minos" "$MAX_MINOS" <<'PYMINOS'
import sys
binary, minos, max_minos = sys.argv[1], sys.argv[2], sys.argv[3]
def parse_ver(s: str) -> tuple[int, ...]:
    return tuple(int(p) for p in s.split("."))
if parse_ver(minos) > parse_ver(max_minos):
    raise SystemExit(f"{binary}: minos {minos} exceeds maximum supported {max_minos}")
PYMINOS
}

if [[ "$DRY_RUN" -eq 0 ]]; then
  test -d "$APP"
  test -f "$DMG"
  test -f "$APP/Contents/embedded.provisionprofile"
  test -x "$APP/Contents/MacOS/Axrel"
  test -x "$APP/Contents/MacOS/axrel"
  test -x "$APP/Contents/MacOS/axrel-proxy"
  for arch_bin in "$APP/Contents/MacOS/Axrel" "$APP/Contents/MacOS/axrel" "$APP/Contents/MacOS/axrel-proxy"; do
    [[ "$(lipo -archs "$arch_bin")" == "arm64" ]]
  done
fi

run codesign --verify --deep --strict --verbose=2 "$APP"
run codesign --verify --strict --verbose=2 "$APP/Contents/MacOS/axrel"
run codesign --verify --strict --verbose=2 "$APP/Contents/MacOS/axrel-proxy"
verify_minos "$APP/Contents/MacOS/Axrel"
verify_minos "$APP/Contents/MacOS/axrel"
verify_minos "$APP/Contents/MacOS/axrel-proxy"
if [[ "$DRY_RUN" -eq 0 ]]; then
  APP_ENTITLEMENTS="$(codesign -d --entitlements :- "$APP" 2>/dev/null)"
  grep -q "${TEAM_ID}.axrel" <<<"$APP_ENTITLEMENTS"
  ! grep -q "@TEAM_ID@" <<<"$APP_ENTITLEMENTS"
  CLI_ENTITLEMENTS="$(codesign -d --entitlements :- "$APP/Contents/MacOS/axrel" 2>/dev/null || true)"
  PROXY_ENTITLEMENTS="$(codesign -d --entitlements :- "$APP/Contents/MacOS/axrel-proxy" 2>/dev/null || true)"
  ! grep -q "keychain-access-groups" <<<"$CLI_ENTITLEMENTS"
  ! grep -q "keychain-access-groups" <<<"$PROXY_ENTITLEMENTS"
  ! otool -L "$APP/Contents/MacOS/axrel" | grep -q "Security.framework"
  ! otool -L "$APP/Contents/MacOS/axrel-proxy" | grep -q "Security.framework"
  BUNDLE_ID="$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" "$APP/Contents/Info.plist")"
  [[ "$BUNDLE_ID" == "dev.axrel.desktop" ]]
  for signed_item in "$APP" "$APP/Contents/MacOS/axrel" "$APP/Contents/MacOS/axrel-proxy"; do
    DETAILS="$(codesign -dv --verbose=4 "$signed_item" 2>&1)"
    grep -q "TeamIdentifier=${TEAM_ID}" <<<"$DETAILS"
    grep -q "Authority=Developer ID Application" <<<"$DETAILS"
  done
fi
run spctl --assess --type exec --verbose=2 "$APP"
run xcrun stapler validate "$APP"
run "$APP/Contents/MacOS/Axrel" --version
run "$APP/Contents/MacOS/axrel" --version

run hdiutil verify "$DMG"
run xcrun stapler validate "$DMG"
MOUNT_DIR="$(mktemp -d "${TMPDIR:-/tmp}/axrel-dmg-verify.XXXXXX")"
trap 'hdiutil detach "$MOUNT_DIR" -quiet >/dev/null 2>&1 || true; rmdir "$MOUNT_DIR" >/dev/null 2>&1 || true' EXIT
run hdiutil attach -nobrowse -readonly -mountpoint "$MOUNT_DIR" "$DMG"
if [[ "$DRY_RUN" -eq 0 ]]; then
  test -d "$MOUNT_DIR/Axrel.app"
  test -x "$MOUNT_DIR/Axrel.app/Contents/MacOS/Axrel"
  test -x "$MOUNT_DIR/Axrel.app/Contents/MacOS/axrel"
  test -x "$MOUNT_DIR/Axrel.app/Contents/MacOS/axrel-proxy"
  cmp -s "$APP/Contents/MacOS/Axrel" "$MOUNT_DIR/Axrel.app/Contents/MacOS/Axrel"
  cmp -s "$APP/Contents/MacOS/axrel" "$MOUNT_DIR/Axrel.app/Contents/MacOS/axrel"
  cmp -s "$APP/Contents/MacOS/axrel-proxy" "$MOUNT_DIR/Axrel.app/Contents/MacOS/axrel-proxy"
fi
run codesign --verify --deep --strict --verbose=2 "$MOUNT_DIR/Axrel.app"
run hdiutil detach "$MOUNT_DIR" -quiet
rmdir "$MOUNT_DIR" >/dev/null 2>&1 || true
echo "verified release artifacts: $APP $DMG"
