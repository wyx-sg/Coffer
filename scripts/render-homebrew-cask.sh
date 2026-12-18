#!/usr/bin/env bash
# Render a Homebrew Cask for one or more architecture-specific DMG artifacts.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TEMPLATE="$ROOT/packaging/homebrew/Casks/coffer.rb.template"

VERSION=""
OUTPUT=""
DRY_RUN=0
DMGS=()

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version) VERSION="${2:-}"; shift 2 ;;
    --dmg) DMGS+=("${2:-}"); shift 2 ;;
    --output) OUTPUT="${2:-}"; shift 2 ;;
    --dry-run) DRY_RUN=1; shift ;;
    *)
      echo "usage: scripts/render-homebrew-cask.sh --version <ver> --dmg <target=path> [--dmg ...] --output <file> [--dry-run]" >&2
      exit 2
      ;;
  esac
done

if [[ -z "$VERSION" || -z "$OUTPUT" || ${#DMGS[@]} -eq 0 ]]; then
  echo "usage: scripts/render-homebrew-cask.sh --version <ver> --dmg <target=path> [--dmg ...] --output <file> [--dry-run]" >&2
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

blocks=""
seen_arches=" "
for entry in "${DMGS[@]}"; do
  target="${entry%%=*}"
  dmg="${entry#*=}"
  case "$target" in
    aarch64-apple-darwin) arch_key="arm" ;;
    x86_64-apple-darwin) arch_key="intel" ;;
    *)
      echo "unsupported DMG target for Cask: $target" >&2
      exit 2
      ;;
  esac
  case "$seen_arches" in
    *" $arch_key "*)
      echo "duplicate DMG target for Cask: $target" >&2
      exit 2
      ;;
  esac
  seen_arches+="$arch_key "
  if [[ "$DRY_RUN" -eq 1 ]]; then
    hash="DRYRUN"
    echo "+ sha256 $dmg"
  else
    if [[ ! -f "$dmg" ]]; then
      echo "missing DMG: $dmg" >&2
      exit 1
    fi
    hash="$(sha256_file "$dmg")"
  fi
  asset="Coffer_${VERSION}_${target}.dmg"
  blocks+="  on_${arch_key} do
    url \"https://github.com/wyx-sg/Coffer/releases/download/v#{version}/${asset}\"
    sha256 \"${hash}\"
  end
"$'\n'
done

rendered="$(<"$TEMPLATE")"
rendered="${rendered//@VERSION@/$VERSION}"
rendered="${rendered/@ARCH_BLOCKS@/$blocks}"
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
