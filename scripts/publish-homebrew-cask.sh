#!/usr/bin/env bash
# Publish the rendered Apple Silicon Cask to the Homebrew tap repository.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION=""
CASK=""
TAP_REPO="wyx-sg/homebrew-tap"
TAP_PATH="Casks/coffer.rb"
BRANCH=""
DRY_RUN=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version) VERSION="${2:-}"; shift 2 ;;
    --cask) CASK="${2:-}"; shift 2 ;;
    --tap-repo) TAP_REPO="${2:-}"; shift 2 ;;
    --tap-path) TAP_PATH="${2:-}"; shift 2 ;;
    --branch) BRANCH="${2:-}"; shift 2 ;;
    --dry-run) DRY_RUN=1; shift ;;
    *)
      echo "usage: scripts/publish-homebrew-cask.sh --version <ver> --cask <file> [--tap-repo owner/repo] [--tap-path Casks/coffer.rb] [--branch branch] [--dry-run]" >&2
      exit 2
      ;;
  esac
done

if [[ -z "$VERSION" || -z "$CASK" ]]; then
  echo "--version and --cask are required" >&2
  exit 2
fi
if [[ ! -f "$CASK" ]]; then
  echo "missing Cask file: $CASK" >&2
  exit 1
fi

if ! grep -qF "version \"${VERSION}\"" "$CASK"; then
  echo "Cask version does not match ${VERSION}" >&2
  exit 1
fi
if ! grep -qF "depends_on arch: :arm64" "$CASK"; then
  echo "Cask is missing depends_on arch: :arm64" >&2
  exit 1
fi
if ! grep -qE 'sha256 "[0-9a-f]{64}"' "$CASK"; then
  echo "Cask is missing a rendered sha256" >&2
  exit 1
fi
if grep -qE '@(VERSION|SHA256|TEAM_ID)@|x86_64|linux|Linux' "$CASK"; then
  echo "Cask contains an unrendered placeholder or non-Apple-Silicon target" >&2
  exit 1
fi
if command -v ruby >/dev/null 2>&1; then
  ruby -c "$CASK" >/dev/null
fi

if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "+ gh auth setup-git"
  echo "+ gh repo clone ${TAP_REPO} <temp-tap-dir> -- --depth 1"
  if [[ -n "$BRANCH" ]]; then
    echo "+ git -C <temp-tap-dir> checkout -B ${BRANCH}"
  fi
  echo "+ cp ${CASK} <temp-tap-dir>/${TAP_PATH}"
  echo "+ git -C <temp-tap-dir> add ${TAP_PATH}"
  echo "+ git -C <temp-tap-dir> commit -m \"coffer ${VERSION}\""
  echo "+ git -C <temp-tap-dir> push -u origin HEAD:${BRANCH:-main}"
  echo "Cask publish dry-run complete: no network or tap changes were made"
  exit 0
fi

if ! command -v gh >/dev/null 2>&1; then
  echo "gh CLI is required to publish the Homebrew Cask" >&2
  exit 2
fi
if [[ -z "${GH_TOKEN:-}" ]]; then
  echo "GH_TOKEN must have write access to ${TAP_REPO}" >&2
  exit 2
fi

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/coffer-tap.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT
gh auth setup-git
gh repo clone "$TAP_REPO" "$TMP_DIR/tap" -- --depth 1
TAP_DIR="$TMP_DIR/tap"
if [[ -n "$BRANCH" ]]; then
  git -C "$TAP_DIR" checkout -B "$BRANCH"
fi
TARGET_FILE="$TAP_DIR/$TAP_PATH"
mkdir -p "$(dirname "$TARGET_FILE")"
cp "$CASK" "$TARGET_FILE"
if [[ -z "$(git -C "$TAP_DIR" status --porcelain -- "$TAP_PATH")" ]]; then
  echo "Homebrew tap already has coffer ${VERSION}; nothing to publish"
  exit 0
fi
git -C "$TAP_DIR" config user.name "github-actions[bot]"
git -C "$TAP_DIR" config user.email "41898282+github-actions[bot]@users.noreply.github.com"
git -C "$TAP_DIR" add "$TAP_PATH"
git -C "$TAP_DIR" commit -m "coffer ${VERSION}"
PUSH_BRANCH="$BRANCH"
if [[ -z "$PUSH_BRANCH" ]]; then
  PUSH_BRANCH="$(git -C "$TAP_DIR" symbolic-ref --short HEAD 2>/dev/null || echo main)"
fi
git -C "$TAP_DIR" push -u origin "HEAD:${PUSH_BRANCH}"
echo "published Homebrew Cask to ${TAP_REPO} (${TAP_PATH})"
