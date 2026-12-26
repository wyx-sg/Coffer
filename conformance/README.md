# Axrel Conformance Suite

Language-agnostic black-box conformance tests for Axrel. Every test talks to a
Axrel implementation only through its CLI, daemon/proxy/MCP protocols and
vault files. The same tests run against v1 (`main`) and v2 (`v2`) drivers.

## Running

From the repository root:

```bash
# v2 (default): build the debug binaries first
cargo build --bin axrel --bin axrel-proxy
uv run --project conformance pytest conformance --impl v2 -v

# v1: point AXREL_V1_ROOT at a main-branch worktree with backend/.venv synced
AXREL_V1_ROOT=/path/to/axrel-main-worktree \
  uv run --project conformance pytest conformance --impl v1 -v
```

Fakes and fake agents need no Axrel binary:

```bash
uv run --project conformance pytest conformance/tests/test_fakes_selfcheck.py -v
```

`make conformance-v2` and `make conformance-v1` are thin shortcuts.

## Isolation

- Every test gets its own short temporary `HOME` under `/tmp/cf-<8hex>` so macOS
  Unix socket paths stay well below the 104-byte limit.
- Ambient proxy variables, API keys, `AXREL_*` overrides and real user homes
  are stripped from the child environment.
- v2 refuses to run unless `axrel doctor --json` reports a `home_dir` inside the
  isolated temp HOME (a release binary ignores `$HOME`; it must never touch the
  real `~/.axrel`).
- v1 runs from its worktree virtualenv with dynamic free port ranges so it never
  collides with a daily daemon on 38470 or proxy on 38471. The Keychain backend
  is forced to fail so development builds use the isolated `master.key`.
- Fakes bind `127.0.0.1:0` (OS-assigned ports) and are torn down with their test.

## Options

| Flag | Env fallback | Default | Meaning |
|---|---|---|---|
| `--impl` | `AXREL_IMPL` | `v2` | Target implementation: `v1` or `v2` |
| `--v1-root` | `AXREL_V1_ROOT` | none (`--impl v1` requires it) | main-branch worktree root containing `backend/` |
| `--v2-bin` | `AXREL_V2_BIN` | `<repo>/target/debug/axrel` | v2 binary path |
| `--keep-tmp` | `AXREL_KEEP_TMP` | `false` | Keep temporary HOME dirs and print their paths |
| `--strict-capabilities` | `AXREL_STRICT_CAPABILITIES` | `false` | Turn unsupported-capability skips into failures |
| `--daemon-timeout` | `AXREL_DAEMON_TIMEOUT` | v2 `10.0` / v1 `20.0` | Daemon start/health timeout in seconds |

## Capabilities

All `@requires("capability")` names live in `capabilities.py` as the single
whitelist. Unknown names fail immediately at collection time. Each driver
declares what it supports; unsupported tests skip unless
`--strict-capabilities` is set, and the terminal summary prints a per-domain
progress table.

## Writing tests

- Interact only through `driver.cli(...)`, `driver.vault()`, and documented wire
  protocols. Never import `axrel` internals and never read private database
  tables.
- Use the fakes in `fakes/` instead of the network. They bind loopback port 0.
- Keep fixtures generic: no organization names, internal domains, or real
  credentials anywhere under `conformance/`.
- Keep Python modules small and focused (aim for <= 350 lines).
