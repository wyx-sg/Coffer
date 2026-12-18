#!/usr/bin/env bash
# Offline verification for release scripts: syntax, dry-run commands, Cask rendering, 4-target CLI plan.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

SCRIPTS=(
  scripts/package-macos.sh
  scripts/verify-macos-release.sh
  scripts/render-homebrew-cask.sh
  scripts/build-cli-artifacts.sh
)
for script in "${SCRIPTS[@]}"; do
  bash -n "$script"
done

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/coffer-release-check.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

PKG_OUT="$TMP_DIR/package-dry.txt"
scripts/package-macos.sh --dry-run >"$PKG_OUT"
for expected in \
  "-p coffer-proxy --bin coffer-proxy" \
  "-p coffer-cli --bin coffer" \
  "cargo tauri build --bundles app" \
  "codesign --force --timestamp --options runtime" \
  "notarytool submit" \
  "stapler staple" \
  "codesign --verify --deep --strict" \
  "on_arm do"; do
  grep -qF -- "$expected" "$PKG_OUT"
done
grep -qF "dry-run complete" "$PKG_OUT"

VERIFY_OUT="$TMP_DIR/verify-dry.txt"
scripts/verify-macos-release.sh \
  --app "$TMP_DIR/Coffer.app" \
  --dmg "$TMP_DIR/Coffer.dmg" \
  --team-id TEAMID \
  --dry-run >"$VERIFY_OUT"
for expected in \
  "codesign --verify --deep --strict" \
  "spctl --assess" \
  "xcrun stapler validate" \
  "hdiutil verify" \
  "hdiutil attach" \
  "hdiutil detach"; do
  grep -qF -- "$expected" "$VERIFY_OUT"
done

printf 'arm-dmg' >"$TMP_DIR/Coffer_1.0.0_aarch64-apple-darwin.dmg"
printf 'intel-dmg' >"$TMP_DIR/Coffer_1.0.0_x86_64-apple-darwin.dmg"
scripts/render-homebrew-cask.sh \
  --version 1.0.0 \
  --dmg "aarch64-apple-darwin=$TMP_DIR/Coffer_1.0.0_aarch64-apple-darwin.dmg" \
  --dmg "x86_64-apple-darwin=$TMP_DIR/Coffer_1.0.0_x86_64-apple-darwin.dmg" \
  --output "$TMP_DIR/coffer.rb"
RENDERED="$TMP_DIR/coffer.rb"
grep -qF 'version "1.0.0"' "$RENDERED"
grep -qF "on_arm do" "$RENDERED"
grep -qF "on_intel do" "$RENDERED"
grep -qF "Coffer_1.0.0_aarch64-apple-darwin.dmg" "$RENDERED"
grep -qF "Coffer_1.0.0_x86_64-apple-darwin.dmg" "$RENDERED"
if grep -qE '@(VERSION|ARCH_BLOCKS|TEAM_ID)@' "$RENDERED"; then
  echo "unrendered placeholder remains in $RENDERED" >&2
  exit 1
fi
if command -v ruby >/dev/null 2>&1; then
  ruby -c "$RENDERED" >/dev/null
fi

CLI_OUT="$TMP_DIR/cli-dry.txt"
scripts/build-cli-artifacts.sh --dry-run >"$CLI_OUT"
for target in \
  aarch64-apple-darwin \
  x86_64-apple-darwin \
  x86_64-unknown-linux-gnu \
  aarch64-unknown-linux-gnu; do
  grep -qF -- "$target" "$CLI_OUT"
  grep -qF -- "-p coffer-cli -p coffer-proxy" "$CLI_OUT"
done
grep -qF '"binaries": [' "$CLI_OUT"
grep -qF '"coffer-proxy"' "$CLI_OUT"

echo "release ops dry-run checks passed"
