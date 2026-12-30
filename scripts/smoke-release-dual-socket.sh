#!/usr/bin/env bash
# End-to-end --release dual-socket smoke gate:
# 1. Builds release `axrel` and `axrel-proxy` binaries.
# 2. Verifies zero `Security.framework` linkage on both binaries (ADR-0003).
# 3. Verifies release `axrel` CLI binary basic execution & zero-keychain daemon refusal.
# 4. Runs `--release` dual-socket daemon integration smoke test in an isolated temp home
#    (verifies 200 on admin.sock reads, 404 on agent.sock admin routes, and native 403
#    `peer_not_authorized` default-deny on unsigned admin.sock mutations without touching ~/.axrel).
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> [1/4] Building --release axrel and axrel-proxy"
cargo build --release --bin axrel --bin axrel-proxy

echo "==> [2/4] Verifying zero Security.framework linkage & binary size ceilings"
for binary in target/release/axrel target/release/axrel-proxy; do
  test -x "$binary"
  if otool -L "$binary" | grep -q Security.framework; then
    echo "ERROR: $binary must NEVER link Security.framework (ADR-0003)" >&2
    exit 1
  fi
done
axrel_bytes=$(stat -f%z target/release/axrel)
proxy_bytes=$(stat -f%z target/release/axrel-proxy)
echo "OK: release binaries link zero Security.framework (axrel=${axrel_bytes}B, axrel-proxy=${proxy_bytes}B)"
if (( proxy_bytes > 12582912 )); then
  echo "ERROR: axrel-proxy binary (${proxy_bytes}B) exceeds 12 MiB ceiling" >&2
  exit 1
fi
if (( axrel_bytes > 31457280 )); then
  echo "ERROR: axrel binary (${axrel_bytes}B) exceeds 30 MiB ceiling" >&2
  exit 1
fi

echo "==> [3/4] Verifying release axrel CLI sanity & zero-Keychain daemon refusal"
target/release/axrel --version
target/release/axrel completions zsh >/dev/null
tmp_home="$(mktemp -d "${TMPDIR:-/tmp}/axrel-smoke-cli.XXXXXX")"
if HOME="$tmp_home" AXREL_HOME="$tmp_home/.axrel" AXREL_TEST_KEY_HEX="" target/release/axrel daemon --json >/dev/null 2>&1; then
  rm -rf "$tmp_home"
  echo "ERROR: zero-Keychain release axrel daemon unexpectedly succeeded without a master key" >&2
  exit 1
fi
rm -rf "$tmp_home"

echo "==> [4/4] Running --release dual-socket smoke test (isolated temp home)"
cargo test --release -p axrel-daemon --test release_dual_socket_smoke -- --nocapture

echo "smoke-release-dual-socket: OK"
