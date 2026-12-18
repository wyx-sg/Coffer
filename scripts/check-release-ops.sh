#!/usr/bin/env bash
# Offline verification for release scripts: syntax, updater manifest, Cask/CLI plan, publication dry-runs and verifier fixture.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

SCRIPTS=(
  scripts/package-macos.sh
  scripts/verify-macos-release.sh
  scripts/render-homebrew-cask.sh
  scripts/build-cli-artifacts.sh
  scripts/publish-github-release.sh
  scripts/publish-homebrew-cask.sh
)
for script in "${SCRIPTS[@]}"; do
  bash -n "$script"
done
for py in scripts/generate_latest_json.py scripts/verify_published_release.py; do
  python3 -m py_compile "$py"
done

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/coffer-release-check.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

PKG_OUT="$TMP_DIR/package-dry.txt"
scripts/package-macos.sh --dry-run >"$PKG_OUT"
for expected in \
  "-p coffer-proxy --bin coffer-proxy" \
  "-p coffer-cli --bin coffer" \
  "cargo tauri build --bundles app" \
  "aarch64-apple-darwin" \
  "codesign --force --timestamp --options runtime" \
  "notarytool submit" \
  "stapler staple" \
  "cargo tauri signer sign --app-version" \
  "generate_latest_json.py" \
  "codesign --verify --deep --strict" \
  "depends_on arch: :arm64"; do
  grep -qF -- "$expected" "$PKG_OUT"
done
if grep -q "x86_64" "$PKG_OUT"; then
  echo "unexpected x86_64 release artifact in package dry-run" >&2
  exit 1
fi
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

printf 'arm64-dmg' >"$TMP_DIR/Coffer_1.0.0_aarch64-apple-darwin.dmg"
scripts/render-homebrew-cask.sh \
  --version 1.0.0 \
  --dmg "$TMP_DIR/Coffer_1.0.0_aarch64-apple-darwin.dmg" \
  --output "$TMP_DIR/coffer.rb"
RENDERED="$TMP_DIR/coffer.rb"
grep -qF 'version "1.0.0"' "$RENDERED"
grep -qF 'depends_on arch: :arm64' "$RENDERED"
grep -qF "Coffer_#{version}_aarch64-apple-darwin.dmg" "$RENDERED"
if grep -qE '@(VERSION|SHA256|TEAM_ID)@' "$RENDERED" || grep -q "x86_64" "$RENDERED"; then
  echo "unexpected placeholder or Intel artifact in $RENDERED" >&2
  exit 1
fi
if command -v ruby >/dev/null 2>&1; then
  ruby -c "$RENDERED" >/dev/null
fi

echo "publish-github-release dry-run"
PUBLISH_OUT="$TMP_DIR/publish-dry.txt"
scripts/publish-github-release.sh --version 1.0.0 --tag v1.0.0 --dist "$TMP_DIR/missing-dist" --dry-run >"$PUBLISH_OUT"
for expected in \
  "gh release upload v1.0.0" \
  "gh release create v1.0.0" \
  "Coffer_1.0.0_aarch64-apple-darwin.dmg" \
  "coffer_1.0.0_aarch64-apple-darwin.tar.gz" \
  "latest.json" \
  "coffer.rb"; do
  grep -qF -- "$expected" "$PUBLISH_OUT"
done
grep -qF "publish dry-run complete" "$PUBLISH_OUT"

echo "publish-homebrew-cask dry-run"
CASK_OUT="$TMP_DIR/cask-dry.txt"
scripts/publish-homebrew-cask.sh --version 1.0.0 --cask "$RENDERED" --dry-run >"$CASK_OUT"
for expected in \
  "gh repo clone wyx-sg/homebrew-tap" \
  "cp $RENDERED" \
  "Casks/coffer.rb" \
  "git -C <temp-tap-dir> commit -m \"coffer 1.0.0\""; do
  grep -qF -- "$expected" "$CASK_OUT"
done
grep -qF "Cask publish dry-run complete" "$CASK_OUT"

CLI_OUT="$TMP_DIR/cli-dry.txt"
scripts/build-cli-artifacts.sh --dry-run >"$CLI_OUT"
grep -qF -- "aarch64-apple-darwin" "$CLI_OUT"
grep -qF -- "-p coffer-cli -p coffer-proxy" "$CLI_OUT"
grep -qF '"binaries": [' "$CLI_OUT"
grep -qF '"coffer-proxy"' "$CLI_OUT"
if grep -qE "x86_64|linux|Linux|intel|Intel" "$CLI_OUT"; then
  echo "unexpected non-Apple-Silicon target in CLI artifact dry-run" >&2
  exit 1
fi

RELEASE_DIR="$TMP_DIR/release"
mkdir -p "$RELEASE_DIR" "$TMP_DIR/update-tree/Coffer.app/Contents/MacOS"
cp "$TMP_DIR/Coffer_1.0.0_aarch64-apple-darwin.dmg" "$RELEASE_DIR/"
printf 'zip' >"$RELEASE_DIR/Coffer_1.0.0_aarch64-apple-darwin.zip"
printf 'plist' >"$TMP_DIR/update-tree/Coffer.app/Contents/Info.plist"
printf 'main' >"$TMP_DIR/update-tree/Coffer.app/Contents/MacOS/Coffer"
printf 'proxy' >"$TMP_DIR/update-tree/Coffer.app/Contents/MacOS/coffer-proxy"
tar -czf "$RELEASE_DIR/Coffer_1.0.0_aarch64-apple-darwin.app.tar.gz" -C "$TMP_DIR/update-tree" Coffer.app
python3 - "$RELEASE_DIR/coffer_1.0.0_aarch64-apple-darwin.tar.gz" <<'PYTAR'
import io, sys, tarfile
with tarfile.open(sys.argv[1], "w:gz") as archive:
    for name in ("coffer", "coffer-proxy"):
        info = tarfile.TarInfo(name)
        payload = b"binary"
        info.size = len(payload)
        info.mode = 0o755
        archive.addfile(info, io.BytesIO(payload))
PYTAR
UDATE="2026-12-18T00:00:00Z"
SIG_B64="$(python3 -c 'import base64; print(base64.b64encode(b"untrusted comment: x\ntrusted comment: timestamp:1\tfile:x\tversion:1.0.0\n").decode())')"
printf '%s' "$SIG_B64" >"$TMP_DIR/updater.sig"
python3 scripts/generate_latest_json.py \
  --version 1.0.0 \
  --signature-file "$TMP_DIR/updater.sig" \
  --archive "Coffer_1.0.0_aarch64-apple-darwin.app.tar.gz" \
  --url "https://github.com/wyx-sg/Coffer/releases/download/v1.0.0/Coffer_1.0.0_aarch64-apple-darwin.app.tar.gz" \
  --notes "Release" \
  --pub-date "$UDATE" \
  --output "$RELEASE_DIR/latest.json" >/dev/null
python3 - "$RELEASE_DIR" <<'PYMANIFEST'
import hashlib, json, pathlib, sys
release = pathlib.Path(sys.argv[1])
cli = release / "coffer_1.0.0_aarch64-apple-darwin.tar.gz"
digest = hashlib.sha256(cli.read_bytes()).hexdigest()
manifest = {
    "version": "1.0.0",
    "artifacts": [{
        "target": "aarch64-apple-darwin",
        "asset": cli.name,
        "sha256": digest,
        "version": "1.0.0",
        "binaries": ["coffer", "coffer-proxy"],
    }],
}
(release / "cli-artifacts.json").write_text(json.dumps(manifest, indent=2) + "\n")
PYMANIFEST
cp "$RENDERED" "$RELEASE_DIR/coffer.rb"
python3 scripts/verify_published_release.py \
  --version 1.0.0 \
  --tag v1.0.0 \
  --release-dir "$RELEASE_DIR" \
  --skip-macos-verify >/dev/null
if python3 scripts/verify_published_release.py \
  --version 9.9.9 \
  --tag v9.9.9 \
  --release-dir "$RELEASE_DIR" \
  --skip-macos-verify >/dev/null 2>&1; then
  echo "verifier accepted a mismatched release fixture" >&2
  exit 1
fi

echo "release ops dry-run checks passed"
