#!/usr/bin/env bash
# Build the standalone CLI tarball for the Apple Silicon macOS release target and a manifest.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

DRY_RUN=0
ALLOW_UNSIGNED=0
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    --allow-unsigned) ALLOW_UNSIGNED=1 ;;
    *)
      echo "usage: scripts/build-cli-artifacts.sh [--dry-run] [--allow-unsigned]" >&2
      exit 2
      ;;
  esac
done

TARGETS=(
  "aarch64-apple-darwin"
)
export MACOSX_DEPLOYMENT_TARGET="13.0"
export CARGO_INCREMENTAL="0"
export RUSTFLAGS="${RUSTFLAGS:+${RUSTFLAGS} }--remap-path-prefix=${ROOT}=/axrel"

VERSION="$(awk '/^\[workspace.package\]/{f=1} f && /^version = / {gsub(/"/,"",$3); print $3; exit}' Cargo.toml)"
if [[ -z "$VERSION" ]]; then
  echo "could not read workspace version from Cargo.toml" >&2
  exit 1
fi
DIST="$ROOT/dist"

sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    python3 - "$1" <<'PYHASH'
import hashlib, sys
print(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest())
PYHASH
  fi
}

run() {
  printf '+'
  printf ' %q' "$@"
  printf '\n'
  if [[ "$DRY_RUN" -eq 0 ]]; then
    "$@"
  fi
}

if [[ "$DRY_RUN" -eq 1 ]]; then
  python3 - "$VERSION" "${TARGETS[@]}" <<'PY'
import json, sys
version = sys.argv[1]
targets = sys.argv[2:]
artifacts = [
    {
        "target": target,
        "asset": f"axrel_{version}_{target}.tar.gz",
        "sha256": "DRYRUN",
        "version": version,
        "binaries": ["axrel", "axrel-proxy"],
    }
    for target in targets
]
print(json.dumps({"version": version, "artifacts": artifacts}, indent=2))
PY
  echo "+ export MACOSX_DEPLOYMENT_TARGET=${MACOSX_DEPLOYMENT_TARGET}"
  for target in "${TARGETS[@]}"; do
    echo "+ cargo build --release --locked --target $target -p axrel-cli -p axrel-proxy"
    echo "+ target/${target}/release/axrel completions zsh > <stage>/completions/_axrel"
    echo "+ target/${target}/release/axrel completions bash > <stage>/completions/axrel.bash"
    echo "+ target/${target}/release/axrel completions fish > <stage>/completions/axrel.fish"
    echo "+ env COPYFILE_DISABLE=1 tar --uid 0 --gid 0 --uname '' --gname '' -cf - -C <stage> axrel axrel-proxy completions | gzip -n > dist/axrel_${VERSION}_${target}.tar.gz"
  done
  exit 0
fi

if [[ "$ALLOW_UNSIGNED" -eq 0 ]]; then
  if [[ -z "${APPLE_SIGNING_IDENTITY:-}" ]]; then
    echo "APPLE_SIGNING_IDENTITY is required to sign CLI binaries (pass --allow-unsigned for local unsigned builds)" >&2
    exit 2
  fi
  if [[ -z "${NOTARYTOOL_KEYCHAIN_PROFILE:-}" ]] && [[ -z "${APPLE_ID:-}" || -z "${APPLE_TEAM_ID:-}" || -z "${APPLE_APP_PASSWORD:-}" ]]; then
    echo "notarization credentials required for release CLI binaries (pass --allow-unsigned for local unsigned builds)" >&2
    exit 2
  fi
fi

installed_targets=""
if command -v rustup >/dev/null 2>&1; then
  installed_targets="$(rustup target list --installed)"
fi
for target in "${TARGETS[@]}"; do
  if [[ -n "$installed_targets" ]] && ! grep -qx "$target" <<<"$installed_targets"; then
    echo "Rust target $target is not installed; run: rustup target add $target" >&2
    exit 2
  fi
done

mkdir -p "$DIST"
entries_file="$(mktemp "${TMPDIR:-/tmp}/axrel-cli-manifest.XXXXXX")"
stage_dir=""
trap 'rm -f "$entries_file"; [[ -n "$stage_dir" ]] && rm -rf "$stage_dir"' EXIT
for target in "${TARGETS[@]}"; do
  run cargo build --release --locked --target "$target" -p axrel-cli -p axrel-proxy
  bin_dir="target/${target}/release"
  for binary in axrel axrel-proxy; do
    test -x "$bin_dir/$binary"
    archs="$(lipo -archs "$bin_dir/$binary")"
    case "$archs" in
      *arm64*) ;;
      *)
        echo "$binary is missing arm64 architecture: $archs" >&2
        exit 1
        ;;
    esac
    if otool -L "$bin_dir/$binary" | grep -q "Security.framework"; then
      echo "$binary must not link Security.framework" >&2
      exit 1
    fi
    minos="$(otool -l "$bin_dir/$binary" | awk '/cmd LC_BUILD_VERSION/{f=1} f && $1=="minos"{print $2; exit}')"
    if [[ -z "$minos" ]]; then
      echo "$binary is missing LC_BUILD_VERSION minos" >&2
      exit 1
    fi
    python3 - "$binary" "$minos" "$MACOSX_DEPLOYMENT_TARGET" <<'PYMINOS'
import sys
binary, minos, max_minos = sys.argv[1], sys.argv[2], sys.argv[3]
def parse_ver(s: str) -> tuple[int, ...]:
    return tuple(int(p) for p in s.split("."))
if parse_ver(minos) > parse_ver(max_minos):
    raise SystemExit(f"{binary}: minos {minos} exceeds deployment target {max_minos}")
PYMINOS
  done
  archive="$DIST/axrel_${VERSION}_${target}.tar.gz"
  stage_dir="$(mktemp -d "${TMPDIR:-/tmp}/axrel-cli-stage.XXXXXX")"
  mkdir -p "$stage_dir/completions"
  cp "$bin_dir/axrel" "$bin_dir/axrel-proxy" "$stage_dir/"
  if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
    for binary in axrel axrel-proxy; do
      run codesign --force --timestamp --options runtime --sign "$APPLE_SIGNING_IDENTITY" "$stage_dir/$binary"
      run codesign --verify --strict --verbose=2 "$stage_dir/$binary"
    done
    if [[ -n "${NOTARYTOOL_KEYCHAIN_PROFILE:-}" ]]; then
      for binary in axrel axrel-proxy; do
        notary_zip="$stage_dir/cli-notary.zip"
        run ditto -c -k "$stage_dir/$binary" "$notary_zip"
        run xcrun notarytool submit "$notary_zip" --keychain-profile "$NOTARYTOOL_KEYCHAIN_PROFILE" --wait
        rm -f "$notary_zip"
      done
    elif [[ -n "${APPLE_ID:-}" && -n "${APPLE_TEAM_ID:-}" && -n "${APPLE_APP_PASSWORD:-}" ]]; then
      for binary in axrel axrel-proxy; do
        notary_zip="$stage_dir/cli-notary.zip"
        run ditto -c -k "$stage_dir/$binary" "$notary_zip"
        # Never route the password through run(): it echoes every argument.
        xcrun notarytool submit "$notary_zip" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_PASSWORD" --wait
        rm -f "$notary_zip"
      done
    fi
  fi
  "$bin_dir/axrel" completions zsh >"$stage_dir/completions/_axrel"
  "$bin_dir/axrel" completions bash >"$stage_dir/completions/axrel.bash"
  "$bin_dir/axrel" completions fish >"$stage_dir/completions/axrel.fish"
  if [[ -n "${SOURCE_DATE_EPOCH:-}" ]]; then
    python3 - "$stage_dir" "$SOURCE_DATE_EPOCH" <<'PYMTIME'
import os, pathlib, sys
root, ts = pathlib.Path(sys.argv[1]), int(sys.argv[2])
for p in sorted(root.rglob("*"), reverse=True):
    os.utime(p, (ts, ts), follow_symlinks=False)
os.utime(root, (ts, ts), follow_symlinks=False)
PYMTIME
  fi
  run bash -c 'COPYFILE_DISABLE=1 tar --no-xattrs --no-mac-metadata --uid 0 --gid 0 --uname "" --gname "" -cf - -C "$1" axrel axrel-proxy completions | gzip -n > "$2"' _ "$stage_dir" "$archive"
  rm -rf "$stage_dir"
  stage_dir=""
  hash="$(sha256_file "$archive")"
  python3 -c 'import json, sys; print(json.dumps({"target": sys.argv[1], "asset": sys.argv[2], "sha256": sys.argv[3], "version": sys.argv[4], "binaries": ["axrel", "axrel-proxy"]}))' \
    "$target" "axrel_${VERSION}_${target}.tar.gz" "$hash" "$VERSION" >>"$entries_file"
done
python3 -c 'import json, pathlib, sys; entries = [json.loads(line) for line in pathlib.Path(sys.argv[2]).read_text(encoding="utf-8").splitlines() if line.strip()]; pathlib.Path(sys.argv[3]).write_text(json.dumps({"version": sys.argv[1], "artifacts": entries}, indent=2) + "\n", encoding="utf-8")' \
  "$VERSION" "$entries_file" "$DIST/cli-artifacts.json"
echo "CLI artifacts written to $DIST"
