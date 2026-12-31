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
  scripts/generate-sbom.sh
  scripts/publish-github-release.sh
  scripts/publish-homebrew-cask.sh
)
for script in "${SCRIPTS[@]}"; do
  bash -n "$script"
done
for py in scripts/generate_latest_json.py scripts/verify_published_release.py; do
  python3 -m py_compile "$py"
done

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/axrel-release-check.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

PKG_OUT="$TMP_DIR/package-dry.txt"
scripts/package-macos.sh --dry-run >"$PKG_OUT"
for expected in \
  "export MACOSX_DEPLOYMENT_TARGET=13.0" \
  "-p axrel-proxy --bin axrel-proxy" \
  "-p axrel-cli --bin axrel" \
  "cargo tauri build --bundles app" \
  "aarch64-apple-darwin" \
  "embedded.provisionprofile" \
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
if grep -qF "dry-run-password" "$PKG_OUT" || grep -qF "APPLE_APP_PASSWORD" "$PKG_OUT"; then
  echo "package dry-run leaked the Apple app password" >&2
  exit 1
fi
grep -qF "cd crates/axrel-desktop" "$PKG_OUT"
grep -qF "COPYFILE_DISABLE=1" "$PKG_OUT"
python3 - "$PKG_OUT" <<'PYPKG'
import pathlib, sys
lines = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8").splitlines()
staple = next(
    (i for i, line in enumerate(lines) if "xcrun stapler staple" in line and "Axrel.app" in line),
    None,
)
if staple is None:
    raise SystemExit("package dry-run did not staple Axrel.app")
zip_lines = [
    i
    for i, line in enumerate(lines)
    if "ditto -c -k --keepParent" in line and line.rstrip().endswith(".zip")
]
if not any(i > staple for i in zip_lines):
    raise SystemExit("package dry-run did not recreate the ZIP after stapling Axrel.app")
PYPKG

VERIFY_OUT="$TMP_DIR/verify-dry.txt"
scripts/verify-macos-release.sh \
  --app "$TMP_DIR/Axrel.app" \
  --dmg "$TMP_DIR/Axrel.dmg" \
  --team-id TEAMID \
  --dry-run >"$VERIFY_OUT"
for expected in \
  "codesign --verify --deep --strict" \
  "LC_BUILD_VERSION minos <= 13.0" \
  "spctl --assess" \
  "xcrun stapler validate" \
  "Axrel --version" \
  "hdiutil verify" \
  "hdiutil attach" \
  "hdiutil detach"; do
  grep -qF -- "$expected" "$VERIFY_OUT"
done

printf 'arm64-dmg' >"$TMP_DIR/Axrel_1.0.0_aarch64-apple-darwin.dmg"
scripts/render-homebrew-cask.sh \
  --version 1.0.0 \
  --dmg "$TMP_DIR/Axrel_1.0.0_aarch64-apple-darwin.dmg" \
  --output "$TMP_DIR/axrel.rb"
RENDERED="$TMP_DIR/axrel.rb"
grep -qF 'version "1.0.0"' "$RENDERED"
grep -qF 'depends_on arch: :arm64' "$RENDERED"
grep -qF "Axrel_#{version}_aarch64-apple-darwin.dmg" "$RENDERED"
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
  "Axrel_1.0.0_aarch64-apple-darwin.dmg" \
  "axrel_1.0.0_aarch64-apple-darwin.tar.gz" \
  "latest.json" \
  "axrel.rb" \
  "axrel_1.0.0_sbom-rust.cdx.json" \
  "axrel_1.0.0_sbom-ui.cdx.json"; do
  grep -qF -- "$expected" "$PUBLISH_OUT"
done
grep -qF "publish dry-run complete" "$PUBLISH_OUT"

echo "publish-homebrew-cask dry-run"
CASK_OUT="$TMP_DIR/cask-dry.txt"
scripts/publish-homebrew-cask.sh --version 1.0.0 --cask "$RENDERED" --dry-run >"$CASK_OUT"
for expected in \
  "gh repo clone wyx-sg/homebrew-tap" \
  "cp $RENDERED" \
  "Casks/axrel.rb" \
  "git -C <temp-tap-dir> commit -m \"axrel 1.0.0\""; do
  grep -qF -- "$expected" "$CASK_OUT"
done
grep -qF "Cask publish dry-run complete" "$CASK_OUT"

echo "publish-homebrew-cask local bare-repo publish (new + update)"
printf 'arm64-dmg-v2' >"$TMP_DIR/Axrel_1.0.1_aarch64-apple-darwin.dmg"
scripts/render-homebrew-cask.sh \
  --version 1.0.1 \
  --dmg "$TMP_DIR/Axrel_1.0.1_aarch64-apple-darwin.dmg" \
  --output "$TMP_DIR/axrel-1.0.1.rb"
LOCAL_TAP="$TMP_DIR/homebrew-tap.git"
git init --bare --initial-branch=main "$LOCAL_TAP" >/dev/null
FAKE_BIN="$TMP_DIR/fake-bin"
mkdir -p "$FAKE_BIN"
cat >"$FAKE_BIN/gh" <<'FAKEGH'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "auth" && "${2:-}" == "setup-git" ]]; then
  exit 0
fi
if [[ "${1:-}" == "repo" && "${2:-}" == "clone" ]]; then
  dest="${4:?}"
  exec git clone "${AXREL_TEST_TAP_BARE:?}" "$dest"
fi
echo "unexpected gh invocation: $*" >&2
exit 1
FAKEGH
chmod +x "$FAKE_BIN/gh"
PATH="$FAKE_BIN:$PATH" GH_TOKEN=test AXREL_TEST_TAP_BARE="$LOCAL_TAP" \
  scripts/publish-homebrew-cask.sh --version 1.0.0 --cask "$RENDERED" --tap-repo wyx-sg/homebrew-tap \
  >"$TMP_DIR/tap-publish-first.txt"
git --git-dir="$LOCAL_TAP" show refs/heads/main:Casks/axrel.rb | grep -qF 'version "1.0.0"'
PATH="$FAKE_BIN:$PATH" GH_TOKEN=test AXREL_TEST_TAP_BARE="$LOCAL_TAP" \
  scripts/publish-homebrew-cask.sh --version 1.0.1 --cask "$TMP_DIR/axrel-1.0.1.rb" --tap-repo wyx-sg/homebrew-tap \
  >"$TMP_DIR/tap-publish-update.txt"
git --git-dir="$LOCAL_TAP" show refs/heads/main:Casks/axrel.rb | grep -qF 'version "1.0.1"'
PATH="$FAKE_BIN:$PATH" GH_TOKEN=test AXREL_TEST_TAP_BARE="$LOCAL_TAP" \
  scripts/publish-homebrew-cask.sh --version 1.0.1 --cask "$TMP_DIR/axrel-1.0.1.rb" --tap-repo wyx-sg/homebrew-tap \
  >"$TMP_DIR/tap-publish-noop.txt"
grep -qF "nothing to publish" "$TMP_DIR/tap-publish-noop.txt"

CLI_OUT="$TMP_DIR/cli-dry.txt"
scripts/build-cli-artifacts.sh --dry-run >"$CLI_OUT"
grep -qF -- "export MACOSX_DEPLOYMENT_TARGET=13.0" "$CLI_OUT"
grep -qF -- "aarch64-apple-darwin" "$CLI_OUT"
grep -qF -- "-p axrel-cli -p axrel-proxy" "$CLI_OUT"
grep -qF '"binaries": [' "$CLI_OUT"
grep -qF '"axrel-proxy"' "$CLI_OUT"
if grep -qE "x86_64|linux|Linux|intel|Intel" "$CLI_OUT"; then
  echo "unexpected non-Apple-Silicon target in CLI artifact dry-run" >&2
  exit 1
fi

RELEASE_DIR="$TMP_DIR/release"
mkdir -p "$RELEASE_DIR"
cp "$TMP_DIR/Axrel_1.0.0_aarch64-apple-darwin.dmg" "$RELEASE_DIR/"
printf 'zip' >"$RELEASE_DIR/Axrel_1.0.0_aarch64-apple-darwin.zip"
python3 - "$RELEASE_DIR/Axrel_1.0.0_aarch64-apple-darwin.app.tar.gz" <<'PYAPP'
import io, sys, tarfile
with tarfile.open(sys.argv[1], "w:gz") as archive:
    for name, payload, mode in (
        ("Axrel.app/Contents/Info.plist", b"plist", 0o644),
        ("Axrel.app/Contents/MacOS/Axrel", b"main", 0o755),
        ("Axrel.app/Contents/MacOS/axrel", b"cli", 0o755),
        ("Axrel.app/Contents/MacOS/axrel-proxy", b"proxy", 0o755),
    ):
        info = tarfile.TarInfo(name)
        info.size = len(payload)
        info.mode = mode
        archive.addfile(info, io.BytesIO(payload))
PYAPP
python3 - "$RELEASE_DIR/axrel_1.0.0_aarch64-apple-darwin.tar.gz" <<'PYTAR'
import io, sys, tarfile
with tarfile.open(sys.argv[1], "w:gz") as archive:
    for name in ("axrel", "axrel-proxy"):
        info = tarfile.TarInfo(name)
        payload = b"binary"
        info.size = len(payload)
        info.mode = 0o755
        archive.addfile(info, io.BytesIO(payload))
PYTAR
UDATE="2026-12-18T00:00:00Z"
python3 - "$TMP_DIR/updater.sig" "$TMP_DIR/updater-prefix.sig" <<'PYSIG'
import base64, pathlib, sys

def write_signature(path: str, trusted_version: str, untrusted: str = "x") -> None:
    lines = [
        f"untrusted comment: {untrusted}",
        base64.b64encode(b"Ed" + b"\x01" * 8 + b"\x02" * 64).decode(),
        f"trusted comment: timestamp:1\tfile:x\tversion:{trusted_version}",
        base64.b64encode(b"\x03" * 64).decode(),
    ]
    pathlib.Path(path).write_text(
        base64.b64encode("\n".join(lines).encode()).decode(), encoding="utf-8"
    )

write_signature(sys.argv[1], "1.0.0")
write_signature(sys.argv[2], "9.9.9", untrusted="version:1.0.0")
PYSIG
python3 scripts/generate_latest_json.py \
  --version 1.0.0 \
  --signature-file "$TMP_DIR/updater.sig" \
  --archive "Axrel_1.0.0_aarch64-apple-darwin.app.tar.gz" \
  --url "https://github.com/wyx-sg/Axrel/releases/download/v1.0.0/Axrel_1.0.0_aarch64-apple-darwin.app.tar.gz" \
  --notes "Release" \
  --pub-date "$UDATE" \
  --output "$RELEASE_DIR/latest.json" >/dev/null
if python3 scripts/generate_latest_json.py \
  --version 1.0.0 \
  --signature-file "$TMP_DIR/updater-prefix.sig" \
  --archive "Axrel_1.0.0_aarch64-apple-darwin.app.tar.gz" \
  --url "https://github.com/wyx-sg/Axrel/releases/download/v1.0.0/Axrel_1.0.0_aarch64-apple-darwin.app.tar.gz" \
  --output "$TMP_DIR/should-not-exist.json" >/dev/null 2>&1; then
  echo "generate_latest_json accepted an untrusted-comment version spoof" >&2
  exit 1
fi
python3 - "$RELEASE_DIR" <<'PYMANIFEST'
import hashlib, json, pathlib, sys
release = pathlib.Path(sys.argv[1])
cli = release / "axrel_1.0.0_aarch64-apple-darwin.tar.gz"
digest = hashlib.sha256(cli.read_bytes()).hexdigest()
manifest = {
    "version": "1.0.0",
    "artifacts": [{
        "target": "aarch64-apple-darwin",
        "asset": cli.name,
        "sha256": digest,
        "version": "1.0.0",
        "binaries": ["axrel", "axrel-proxy"],
    }],
}
(release / "cli-artifacts.json").write_text(json.dumps(manifest, indent=2) + "\n")
PYMANIFEST
cp "$RENDERED" "$RELEASE_DIR/axrel.rb"
SOURCE_DATE_EPOCH=1766016000 scripts/generate-sbom.sh --version 1.0.0 --dist "$RELEASE_DIR" >/dev/null
AXREL_UPDATER_PUBKEY="" python3 scripts/verify_published_release.py \
  --version 1.0.0 \
  --tag v1.0.0 \
  --release-dir "$RELEASE_DIR" \
  --skip-macos-verify >/dev/null
if AXREL_UPDATER_PUBKEY="" python3 scripts/verify_published_release.py \
  --version 9.9.9 \
  --tag v9.9.9 \
  --release-dir "$RELEASE_DIR" \
  --skip-macos-verify >/dev/null 2>&1; then
  echo "verifier accepted a mismatched release fixture" >&2
  exit 1
fi

echo "verify_published_release Ed25519 minisign positive + tamper negative check"
python3 - "$TMP_DIR" <<'PYED25519'
import base64, hashlib, importlib.util, pathlib, sys
spec = importlib.util.spec_from_file_location("vpr", "scripts/verify_published_release.py")
vpr = importlib.util.module_from_spec(spec)
spec.loader.exec_module(vpr)

# Pure-Python Ed25519 sign helper (RFC 8032) for offline CI self-test of our verifier.
def ed_encode(pt):
    x, y, z, _ = pt
    zi = pow(z, vpr._ED_P - 2, vpr._ED_P)
    x = (x * zi) % vpr._ED_P
    y = (y * zi) % vpr._ED_P
    out = bytearray(y.to_bytes(32, "little"))
    if x & 1:
        out[31] |= 0x80
    return bytes(out)

seed = hashlib.sha256(b"axrel-release-ops-ed25519-test-seed").digest()
h = hashlib.sha512(seed).digest()
a_bytes = bytearray(h[:32])
a_bytes[0] &= 248
a_bytes[31] &= 63
a_bytes[31] |= 64
a = int.from_bytes(a_bytes, "little")
pub = ed_encode(vpr._ed_scalarmult(vpr._ED_B, a))
prefix = h[32:]

def sign(msg: bytes) -> bytes:
    r = int.from_bytes(hashlib.sha512(prefix + msg).digest(), "little") % vpr._ED_L
    R = ed_encode(vpr._ed_scalarmult(vpr._ED_B, r))
    k = int.from_bytes(hashlib.sha512(R + pub + msg).digest(), "little") % vpr._ED_L
    S = (r + k * a) % vpr._ED_L
    return R + S.to_bytes(32, "little")

tmp = pathlib.Path(sys.argv[1])
archive = tmp / "ed25519-test.tar.gz"
archive.write_bytes(b"deterministic archive payload for minisign verification\n")
key_id = b"\x11\x22\x33\x44\x55\x66\x77\x88"
raw_pub = b"Ed" + key_id + pub
pub_file = "untrusted comment: test key\n" + base64.b64encode(raw_pub).decode() + "\n"
pub_b64 = base64.b64encode(pub_file.encode()).decode()

prehash = hashlib.blake2b(archive.read_bytes(), digest_size=64).digest()
sig = sign(prehash)
trusted_comment = "trusted comment: timestamp:1766016000\tfile:ed25519-test.tar.gz\tversion:1.0.0"
global_sig = sign(sig + trusted_comment.removeprefix("trusted comment: ").encode())
minisig = (
    "untrusted comment: signature from test key\n"
    + base64.b64encode(b"ED" + key_id + sig).decode() + "\n"
    + trusted_comment + "\n"
    + base64.b64encode(global_sig).decode() + "\n"
)
sig_b64 = base64.b64encode(minisig.encode()).decode()

parsed = vpr.parse_minisign_signature(sig_b64)
assert parsed["trusted_version"] == "1.0.0"
vpr.validate_updater_signature(archive, parsed, pub_b64, require_pubkey=True)
tampered = tmp / "ed25519-tampered.tar.gz"
tampered.write_bytes(b"TAMPERED archive payload\n")
try:
    vpr.validate_updater_signature(tampered, parsed, pub_b64, require_pubkey=True)
    raise SystemExit("verifier accepted tampered archive!")
except SystemExit as exc:
    assert exc.code != 0
# Also verify RFC 8032 non-canonical zero-x rejection (y=1 with sign=1).
bad_pt = bytearray((1).to_bytes(32, "little"))
bad_pt[31] |= 0x80
assert vpr._ed_decode_point(bytes(bad_pt)) is None
PYED25519

echo "generate-sbom offline CycloneDX check"
SOURCE_DATE_EPOCH=1766016000 scripts/generate-sbom.sh --version 1.0.0 --dist "$TMP_DIR/sbom" >/dev/null
python3 - "$TMP_DIR/sbom" "$RELEASE_DIR" <<'PYSBOM'
import json, pathlib, sys
sbom_dir, rel_dir = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
for name in ("axrel_1.0.0_sbom-rust.cdx.json", "axrel_1.0.0_sbom-ui.cdx.json"):
    text = (sbom_dir / name).read_text(encoding="utf-8")
    assert text == (rel_dir / name).read_text(encoding="utf-8"), f"non-deterministic SBOM: {name}"
    doc = json.loads(text)
    assert doc.get("bomFormat") == "CycloneDX", f"bad bomFormat in {name}"
    assert doc.get("specVersion") == "1.5", f"bad specVersion in {name}"
    assert len(doc.get("components", [])) > 0, f"empty components in {name}"
PYSBOM

echo "release workflow SLSA, SBOM & 40-char Action SHA pinning check"
for expected in \
  "id-token: write" \
  "attestations: write" \
  "actions/attest-build-provenance" \
  "SOURCE_DATE_EPOCH" \
  "scripts/generate-sbom.sh"; do
  grep -qF -- "$expected" .github/workflows/release.yml
done
python3 - <<'PYSHA'
import pathlib, re
for wf in sorted(pathlib.Path(".github/workflows").glob("*.yml")):
    for lineno, line in enumerate(wf.read_text(encoding="utf-8").splitlines(), 1):
        m = re.search(r"uses:\s*([^@\s]+)@([^\s#]+)", line)
        if not m:
            continue
        action, ref = m.group(1), m.group(2)
        if not re.fullmatch(r"[0-9a-f]{40}", ref):
            raise SystemExit(
                f"{wf}:{lineno}: action {action}@{ref} must be pinned to a full 40-char commit SHA"
            )
PYSHA

echo "release ops dry-run checks passed"
