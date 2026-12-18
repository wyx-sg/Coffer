#!/usr/bin/env bash
# Build standalone CLI tarballs for the four release targets and a manifest.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

DRY_RUN=0
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    *)
      echo "usage: scripts/build-cli-artifacts.sh [--dry-run]" >&2
      exit 2
      ;;
  esac
done

if [[ -n "${COFFER_CLI_TARGETS:-}" ]]; then
  read -r -a TARGETS <<<"${COFFER_CLI_TARGETS}"
else
  TARGETS=(
    "aarch64-apple-darwin"
    "x86_64-apple-darwin"
    "x86_64-unknown-linux-gnu"
    "aarch64-unknown-linux-gnu"
  )
fi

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
        "asset": f"coffer_{version}_{target}.tar.gz",
        "sha256": "DRYRUN",
        "version": version,
        "binaries": ["coffer", "coffer-proxy"],
    }
    for target in targets
]
print(json.dumps({"version": version, "artifacts": artifacts}, indent=2))
PY
  for target in "${TARGETS[@]}"; do
    echo "+ cargo build --release --locked --target $target -p coffer-cli -p coffer-proxy"
    echo "+ tar -czf dist/coffer_${VERSION}_${target}.tar.gz -C target/${target}/release coffer coffer-proxy"
  done
  exit 0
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
entries_file="$(mktemp "${TMPDIR:-/tmp}/coffer-cli-manifest.XXXXXX")"
trap 'rm -f "$entries_file"' EXIT
first=1
for target in "${TARGETS[@]}"; do
  run cargo build --release --locked --target "$target" -p coffer-cli -p coffer-proxy
  archive="$DIST/coffer_${VERSION}_${target}.tar.gz"
  run tar -czf "$archive" -C "target/${target}/release" coffer coffer-proxy
  hash="$(sha256_file "$archive")"
  if [[ "$first" -eq 0 ]]; then
    echo "," >>"$entries_file"
  fi
  first=0
  printf '  {"target": "%s", "asset": "%s", "sha256": "%s", "version": "%s", "binaries": ["coffer", "coffer-proxy"]}' \
    "$target" "coffer_${VERSION}_${target}.tar.gz" "$hash" "$VERSION" >>"$entries_file"
done
{
  printf '{\n  "version": "%s",\n  "artifacts": [\n' "$VERSION"
  cat "$entries_file"
  printf '\n  ]\n}\n'
} >"$DIST/cli-artifacts.json"
echo "CLI artifacts written to $DIST"
