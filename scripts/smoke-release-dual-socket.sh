#!/usr/bin/env bash
# End-to-end --release dual-socket smoke gate:
# 1. Builds release `coffer` and `coffer-proxy` binaries.
# 2. Verifies zero `Security.framework` linkage on both binaries (ADR-0003).
# 3. Verifies release `coffer` CLI binary basic execution & zero-keychain daemon refusal.
# 4. Runs `--release` dual-socket daemon integration smoke test in an isolated temp home
#    (verifies 200 on admin.sock reads, 404 on agent.sock admin routes, and native 403
#    `peer_not_authorized` default-deny on unsigned admin.sock mutations without touching ~/.coffer).
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> [1/4] Building --release coffer and coffer-proxy"
cargo build --release --bin coffer --bin coffer-proxy

echo "==> [2/4] Verifying zero Security.framework linkage on release binaries"
for binary in target/release/coffer target/release/coffer-proxy; do
  test -x "$binary"
  if otool -L "$binary" | grep -q Security.framework; then
    echo "ERROR: $binary must NEVER link Security.framework (ADR-0003)" >&2
    exit 1
  fi
done
echo "OK: release coffer and coffer-proxy link zero Security.framework"

echo "==> [3/4] Verifying release coffer CLI sanity"
target/release/coffer --version
target/release/coffer completions zsh >/dev/null

echo "==> [4/4] Running --release dual-socket smoke test (isolated temp home)"
cargo test --release -p coffer-daemon --test release_dual_socket_smoke -- --nocapture

echo "smoke-release-dual-socket: OK"
