#!/usr/bin/env bash
# Publish the Apple Silicon release assets (DMG, ZIP, updater archive/latest.json, CLI, Cask) to GitHub Releases.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION=""
TAG=""
DIST="$ROOT/dist"
REPO="wyx-sg/Coffer"
NOTES_FILE=""
PRERELEASE=0
DRY_RUN=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version) VERSION="${2:-}"; shift 2 ;;
    --tag) TAG="${2:-}"; shift 2 ;;
    --dist) DIST="${2:-}"; shift 2 ;;
    --repo) REPO="${2:-}"; shift 2 ;;
    --notes-file) NOTES_FILE="${2:-}"; shift 2 ;;
    --prerelease) PRERELEASE=1; shift ;;
    --dry-run) DRY_RUN=1; shift ;;
    *)
      echo "usage: scripts/publish-github-release.sh --version <ver> [--tag v<ver>] [--dist dir] [--repo owner/repo] [--notes-file file] [--prerelease] [--dry-run]" >&2
      exit 2
      ;;
  esac
done

if [[ -z "$VERSION" ]]; then
  echo "--version is required" >&2
  exit 2
fi
if [[ -z "$TAG" ]]; then
  TAG="v${VERSION}"
fi
if [[ -n "$NOTES_FILE" && ! -f "$NOTES_FILE" && "$DRY_RUN" -eq 0 ]]; then
  echo "release notes file does not exist: $NOTES_FILE" >&2
  exit 2
fi

TARGET="aarch64-apple-darwin"
DMG="$DIST/Coffer_${VERSION}_${TARGET}.dmg"
ZIP="$DIST/Coffer_${VERSION}_${TARGET}.zip"
UPDATER="$DIST/Coffer_${VERSION}_${TARGET}.app.tar.gz"
LATEST="$DIST/latest.json"
CLI_TAR="$DIST/coffer_${VERSION}_${TARGET}.tar.gz"
CLI_MANIFEST="$DIST/cli-artifacts.json"
CASK="$DIST/Casks/coffer.rb"
SBOM_RUST="$DIST/coffer_${VERSION}_sbom-rust.cdx.json"
SBOM_UI="$DIST/coffer_${VERSION}_sbom-ui.cdx.json"
ASSETS=("$DMG" "$ZIP" "$UPDATER" "$LATEST" "$CLI_TAR" "$CLI_MANIFEST" "$CASK")
if [[ "$DRY_RUN" -eq 1 || -s "$SBOM_RUST" ]]; then
  ASSETS+=("$SBOM_RUST")
fi
if [[ "$DRY_RUN" -eq 1 || -s "$SBOM_UI" ]]; then
  ASSETS+=("$SBOM_UI")
fi

run() {
  printf '+'
  printf ' %q' "$@"
  printf '\n'
  if [[ "$DRY_RUN" -eq 0 ]]; then
    "$@"
  fi
}

if [[ "$DRY_RUN" -eq 0 ]]; then
  for asset in "${ASSETS[@]}"; do
    if [[ ! -s "$asset" ]]; then
      echo "missing or empty release asset: $asset" >&2
      exit 1
    fi
  done
  if ! command -v gh >/dev/null 2>&1; then
    echo "gh CLI is required to publish a release" >&2
    exit 2
  fi
fi

TITLE="Coffer ${VERSION}"
CREATE_ARGS=(gh release create "$TAG" "${ASSETS[@]}" --repo "$REPO" --title "$TITLE")
if [[ "$PRERELEASE" -eq 1 ]]; then
  CREATE_ARGS+=(--prerelease)
else
  CREATE_ARGS+=(--latest)
fi
if [[ -n "$NOTES_FILE" ]]; then
  CREATE_ARGS+=(--notes-file "$NOTES_FILE")
else
  CREATE_ARGS+=(--generate-notes)
fi

if [[ "$DRY_RUN" -eq 1 ]]; then
  run gh release view "$TAG" --repo "$REPO"
  run gh release upload "$TAG" "${ASSETS[@]}" --repo "$REPO" --clobber
  run "${CREATE_ARGS[@]}"
  echo "publish dry-run complete: no network or release changes were made"
  exit 0
fi

if gh release view "$TAG" --repo "$REPO" >/dev/null 2>&1; then
  run gh release upload "$TAG" "${ASSETS[@]}" --repo "$REPO" --clobber
else
  run "${CREATE_ARGS[@]}"
fi
echo "published GitHub release ${TAG}: ${ASSETS[*]}"
