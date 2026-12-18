#!/usr/bin/env bash
# Build, sign and verify a release Coffer.app bundle.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [[ -z "${APPLE_TEAM_ID:-}" ]]; then
  echo "APPLE_TEAM_ID is required (Apple Developer Team ID used for keychain-access-groups)" >&2
  exit 2
fi
if [[ -z "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  echo "APPLE_SIGNING_IDENTITY is required (Developer ID Application identity)" >&2
  exit 2
fi
export COFFER_TEAM_ID="$APPLE_TEAM_ID"

cargo build --release -p coffer-proxy --bin coffer-proxy
cargo build --release -p coffer-cli --bin coffer
npm --prefix crates/coffer-desktop/ui run build

if cargo tauri --version >/dev/null 2>&1; then
  cargo tauri build --bundles app,dmg
else
  echo "cargo-tauri not found; install it with: cargo install tauri-cli --version '^2'" >&2
  exit 2
fi

APP="target/release/bundle/macos/Coffer.app"
test -d "$APP"
test -x "$APP/Contents/MacOS/coffer"
test -x "$APP/Contents/MacOS/coffer-proxy"

codesign --verify --deep --strict --verbose=2 "$APP"
ENTITLEMENTS="$(codesign -d --entitlements :- "$APP" 2>/dev/null)"
if ! grep -q "${APPLE_TEAM_ID}.coffer" <<<"$ENTITLEMENTS"; then
  echo "rendered keychain-access-groups entitlement missing from $APP" >&2
  exit 1
fi
if grep -q "@TEAM_ID@" <<<"$ENTITLEMENTS"; then
  echo "unrendered @TEAM_ID@ placeholder found in $APP entitlements" >&2
  exit 1
fi
CLI_ENTITLEMENTS="$(codesign -d --entitlements :- "$APP/Contents/MacOS/coffer" 2>/dev/null || true)"
if grep -q "keychain-access-groups" <<<"$CLI_ENTITLEMENTS"; then
  echo "bundled coffer CLI must not carry keychain-access-groups" >&2
  exit 1
fi
codesign --verify --strict --verbose=2 "$APP/Contents/MacOS/coffer"
codesign --verify --strict --verbose=2 "$APP/Contents/MacOS/coffer-proxy"
if otool -L "$APP/Contents/MacOS/coffer" | grep -q "Security.framework"; then
  echo "bundled coffer CLI must not link Security.framework" >&2
  exit 1
fi
echo "verified signed bundle: $APP"
