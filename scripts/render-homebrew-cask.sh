#!/usr/bin/env bash
# Render the Apple Silicon Homebrew Cask for the notarized DMG artifact.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TEMPLATE="$ROOT/packaging/homebrew/Casks/coffer.rb.template"

VERSION=""
OUTPUT=""
DRY_RUN=0
DMG=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version) VERSION="${2:-}"; shift 2 ;;
    --dmg) DMG="${2:-}"; shift 2 ;;
    --output) OUTPUT="${2:-}"; shift 2 ;;
    --dry-run) DRY_RUN=1; shift ;;
    *)
      echo "usage: scripts/render-homebrew-cask.sh --version <ver> --dmg <path> --output <file> [--dry-run]" >&2
      exit 2
      ;;
  esac
done

if [[ -z "$VERSION" || -z "$OUTPUT" || -z "$DMG" ]]; then
  echo "usage: scripts/render-homebrew-cask.sh --version <ver> --dmg <path> --output <file> [--dry-run]" >&2
  exit 2
fi
if [[ ! -f "$TEMPLATE" ]]; then
  echo "missing cask template: $TEMPLATE" >&2
  exit 1
fi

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

if [[ "$DRY_RUN" -eq 1 ]]; then
  hash="DRYRUN"
  echo "+ sha256 $DMG"
else
  if [[ ! -f "$DMG" ]]; then
    echo "missing DMG: $DMG" >&2
    exit 1
  fi
  hash="$(sha256_file "$DMG")"
fi

rendered="$(<"$TEMPLATE")"
rendered="${rendered//@VERSION@/$VERSION}"
rendered="${rendered//@SHA256@/$hash}"
if [[ "$DRY_RUN" -eq 1 ]]; then
  printf '%s\n' "$rendered"
  exit 0
fi
mkdir -p "$(dirname "$OUTPUT")"
printf '%s\n' "$rendered" >"$OUTPUT"
if command -v ruby >/dev/null 2>&1; then
  ruby -c "$OUTPUT" >/dev/null
fi
echo "rendered Cask: $OUTPUT"
