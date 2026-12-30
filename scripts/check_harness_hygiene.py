#!/usr/bin/env python3
"""Enforce Rust coding harness hygiene:
1. Ratchet forbidden `#[allow(...)]` escape hatches (`cognitive_complexity`, `too_many_arguments`, `dead_code`).
2. Require a `// SAFETY:` justification within 3 lines above every `#[allow(unsafe_code)]`,
   and forbid covering more than one `unsafe {}` block under a single `#[allow(unsafe_code)]`.
3. Forbid new bare `tokio::spawn`, `std::thread::spawn`, and `tauri::async_runtime::spawn`
   in non-test production code outside explicit allowlisted drivers.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
CRATES_DIR = ROOT / "crates"

# Per-file ratchet budgets for tracked #[allow(...)] escape hatches (strictly non-increasing).
ALLOW_RATCHET: dict[str, dict[str, int]] = {
    "crates/axrel-app/src/channel/ports.rs": {"too_many_arguments": 1},
    "crates/axrel-cli/src/basic_cmd.rs": {"cognitive_complexity": 1},
    "crates/axrel-cli/src/channel_cmd.rs": {"cognitive_complexity": 1},
    "crates/axrel-cli/src/kb_cmd.rs": {"cognitive_complexity": 1},
    "crates/axrel-cli/src/main.rs": {"cognitive_complexity": 1},
    "crates/axrel-cli/src/ops_view_cmd.rs": {"too_many_arguments": 1},
    "crates/axrel-cli/src/skill_cmd.rs": {"cognitive_complexity": 1},
    "crates/axrel-cli/src/sync_cmd.rs": {"cognitive_complexity": 1},
    "crates/axrel-cli/src/sync_cmd_extra.rs": {"cognitive_complexity": 6},
    "crates/axrel-cli/src/sync_cmd_local.rs": {
        "cognitive_complexity": 10,
        "too_many_arguments": 1,
    },
    "crates/axrel-daemon/src/approvals.rs": {"dead_code": 1},
    "crates/axrel-desktop/src-tauri/src/window_mgr.rs": {"too_many_arguments": 1},
    "crates/axrel-infra/src/channel_engine/engine.rs": {"too_many_arguments": 1},
    "crates/axrel-infra/src/channel_engine/state.rs": {"dead_code": 1},
    "crates/axrel-infra/src/mcp_client.rs": {"too_many_arguments": 1},
    "crates/axrel-infra/src/migrate_v1_write.rs": {"too_many_arguments": 1},
    "crates/axrel-infra/src/proxy_supervisor.rs": {
        "too_many_arguments": 1,
        "cognitive_complexity": 1,
    },
    "crates/axrel-infra/src/skill_drift.rs": {
        "too_many_arguments": 1,
        "cognitive_complexity": 1,
    },
    "crates/axrel-infra/src/sqlite_approvals.rs": {"too_many_arguments": 1},
    "crates/axrel-infra/src/sqlite_approvals_api.rs": {"too_many_arguments": 1},
    "crates/axrel-infra/src/sync/git_objects.rs": {"too_many_arguments": 1},
    "crates/axrel-infra/src/sync/round_merge.rs": {"too_many_arguments": 3},
    "crates/axrel-infra/src/sync/round_merge_support.rs": {"too_many_arguments": 1},
}

# Explicit production allowlist/ratchet for bare `tokio::spawn` (max count, justification).
ALLOWED_TOKIO_SPAWN: dict[str, tuple[int, str]] = {
    "crates/axrel-cli/src/uds_client.rs": (1, "hyper HTTP/1.1 connection driver"),
    "crates/axrel-desktop/src-tauri/src/uds_bridge.rs": (1, "hyper HTTP/1.1 connection driver"),
    "crates/axrel-cli/src/run_cmd.rs": (2, "child stdout/stderr masked stream pumps awaited before return"),
    "crates/axrel-proxy/src/main.rs": (1, "control-socket writer task joined on proxy shutdown"),
    "crates/axrel-infra/src/sqlite_writer.rs": (1, "queue-full graceful shutdown fallback"),
    "crates/axrel-infra/src/mcp_client.rs": (1, "stdio MCP stderr pump task (ratchet)"),
    "crates/axrel-channel-seatalk/src/ws_supervisor.rs": (1, "seatalk ws supervisor loop (ratchet)"),
    "crates/axrel-infra/src/channel_engine/engine.rs": (1, "channel burst timer task (ratchet)"),
    "crates/axrel-infra/src/channel_engine/mod.rs": (2, "channel adapter/engine runtime loops (ratchet)"),
    "crates/axrel-infra/src/channel_telegram/parse.rs": (1, "telegram album debounce task (ratchet)"),
}

# Explicit production allowlist/ratchet for bare `std::thread::spawn`.
ALLOWED_THREAD_SPAWN: dict[str, tuple[int, str]] = {
    "crates/axrel-infra/src/sync/git.rs": (2, "stdout/stderr pipe drain threads joined before git command returns"),
    "crates/axrel-infra/src/launch_agent.rs": (1, "bounded login-shell PATH reader thread with timeout"),
}

# Explicit production allowlist/ratchet for bare `tauri::async_runtime::spawn`.
ALLOWED_TAURI_SPAWN: dict[str, tuple[int, str]] = {
    "crates/axrel-desktop/src-tauri/src/daemon_control.rs": (2, "Tauri startup daemon bootstrap and restart"),
    "crates/axrel-desktop/src-tauri/src/health_watch.rs": (3, "Tauri SSE driver and tray/window health watchers"),
    "crates/axrel-desktop/src-tauri/src/updater.rs": (1, "Tauri post-upgrade self-check task"),
}

TRACKED_ALLOWS = {
    "cognitive_complexity": re.compile(r"#!?\[(?:allow|expect)\([^)]*cognitive_complexity"),
    "too_many_arguments": re.compile(r"#!?\[(?:allow|expect)\([^)]*too_many_arguments"),
    "dead_code": re.compile(r"#!?\[(?:allow|expect)\([^)]*\bdead_code\b"),
}
FORBIDDEN_SAFETY_ALLOW_RE = re.compile(
    r"#!?\[(?:allow|expect)\([^)]*(?:unwrap_used|expect_used|\bpanic\b|indexing_slicing|await_holding_lock|await_holding_refcell_ref|clone_on_ref_ptr)"
)
UNSAFE_ALLOW_RE = re.compile(r"#!?\[(?:allow|expect)\([^)]*\bunsafe_code\b")
UNSAFE_BLOCK_RE = re.compile(r"\bunsafe\s*\{")
SAFETY_COMMENT_RE = re.compile(r"//\s*safety:", re.IGNORECASE)
TOKIO_SPAWN_RE = re.compile(r"\btokio::spawn\s*\(")
THREAD_SPAWN_RE = re.compile(r"\b(?:std::)?thread::spawn\s*\(")
TAURI_SPAWN_RE = re.compile(r"\btauri::async_runtime::spawn\s*\(")
CFG_TEST_RE = re.compile(r"^\s*#\[cfg\((?:test|all\(\s*test\b)")


def is_test_file(rel: str) -> bool:
    return "/tests/" in rel or rel.endswith("_tests.rs") or rel.endswith("/tests.rs")


def non_test_lines(lines: list[str]) -> list[tuple[int, str]]:
    """Yield (1-based lineno, line) excluding `#[cfg(test)] mod ... { ... }` blocks."""
    out: list[tuple[int, str]] = []
    in_cfg_test = False
    awaiting_brace = False
    depth = 0
    for idx, line in enumerate(lines, 1):
        if not in_cfg_test and CFG_TEST_RE.match(line):
            in_cfg_test = True
            awaiting_brace = True
            depth = 0
            continue
        if in_cfg_test:
            opens = line.count("{")
            closes = line.count("}")
            if awaiting_brace and opens > 0:
                awaiting_brace = False
            depth += opens - closes
            if not awaiting_brace and depth <= 0:
                in_cfg_test = False
            elif awaiting_brace and ";" in line:
                # e.g. `#[cfg(test)] #[path = "..."] mod tests;`
                in_cfg_test = False
                awaiting_brace = False
            continue
        out.append((idx, line))
    return out


def count_unsafe_blocks_in_annotated_item(lines: list[str], allow_idx: int) -> int:
    """Count `unsafe {` blocks inside the item annotated by `#[allow(unsafe_code)]`."""
    idx = allow_idx + 1
    while idx < len(lines):
        stripped = lines[idx].strip()
        if not stripped or stripped.startswith("#[") or stripped.startswith("//"):
            idx += 1
            continue
        break
    depth = 0
    started = False
    unsafe_blocks = 0
    for cursor in range(idx, len(lines)):
        line = lines[cursor]
        code = line.split("//", 1)[0]
        unsafe_blocks += len(UNSAFE_BLOCK_RE.findall(code))
        opens = code.count("{")
        closes = code.count("}")
        if opens > 0:
            started = True
        depth += opens - closes
        if started and depth <= 0:
            break
        if not started and ";" in code:
            break
    return unsafe_blocks


def main() -> int:
    errors: list[str] = []
    checked = 0
    allow_total = 0
    spawn_total = 0
    thread_spawn_total = 0
    tauri_spawn_total = 0
    unsafe_total = 0

    for rs_file in sorted(CRATES_DIR.rglob("*.rs")):
        checked += 1
        rel = rs_file.relative_to(ROOT).as_posix()
        lines = rs_file.read_text(encoding="utf-8").splitlines()

        # 1. Every #[allow(unsafe_code)] must have a // SAFETY: comment within 3 lines above
        #    and must cover at most one `unsafe {` block.
        for idx, line in enumerate(lines):
            if UNSAFE_ALLOW_RE.search(line):
                unsafe_total += 1
                window = lines[max(0, idx - 3) : idx]
                if not any(SAFETY_COMMENT_RE.search(prev) for prev in window):
                    errors.append(
                        f"{rel}:{idx + 1}: #[allow(unsafe_code)] requires a `// SAFETY:` comment within 3 lines above"
                    )
                blocks = count_unsafe_blocks_in_annotated_item(lines, idx)
                if blocks > 1:
                    errors.append(
                        f"{rel}:{idx + 1}: #[allow(unsafe_code)] covers {blocks} `unsafe {{}}` blocks (max 1; isolate or consolidate)"
                    )

        if is_test_file(rel):
            continue

        prod_lines = non_test_lines(lines)

        # 2. Ratchet forbidden #[allow(...)] escape hatches in production code.
        counts: dict[str, int] = {}
        for lineno, line in prod_lines:
            if FORBIDDEN_SAFETY_ALLOW_RE.search(line):
                errors.append(
                    f"{rel}:{lineno}: production code must not silence safety clippy lints ({line.strip()})"
                )
            for name, pattern in TRACKED_ALLOWS.items():
                if pattern.search(line):
                    counts[name] = counts.get(name, 0) + 1
                    allow_total += 1
        budget = ALLOW_RATCHET.get(rel, {})
        for name, count in counts.items():
            allowed = budget.get(name, 0)
            if count > allowed:
                errors.append(
                    f"{rel}: #[allow({name})] count {count} exceeds ratchet budget {allowed}"
                )

        # 3. Bare tokio::spawn gate in production code.
        spawns = [lineno for lineno, line in prod_lines if TOKIO_SPAWN_RE.search(line)]
        spawn_total += len(spawns)
        max_spawns = ALLOWED_TOKIO_SPAWN.get(rel, (0, ""))[0]
        if len(spawns) > max_spawns:
            errors.append(
                f"{rel}: bare tokio::spawn count {len(spawns)} (lines {spawns}) exceeds allowlist budget {max_spawns}; use TaskSupervisor"
            )

        # 4. Bare std::thread::spawn gate in production code.
        thread_spawns = [lineno for lineno, line in prod_lines if THREAD_SPAWN_RE.search(line)]
        thread_spawn_total += len(thread_spawns)
        max_thread_spawns = ALLOWED_THREAD_SPAWN.get(rel, (0, ""))[0]
        if len(thread_spawns) > max_thread_spawns:
            errors.append(
                f"{rel}: bare std::thread::spawn count {len(thread_spawns)} (lines {thread_spawns}) exceeds allowlist budget {max_thread_spawns}"
            )

        # 5. Bare tauri::async_runtime::spawn gate in production code.
        tauri_spawns = [lineno for lineno, line in prod_lines if TAURI_SPAWN_RE.search(line)]
        tauri_spawn_total += len(tauri_spawns)
        max_tauri_spawns = ALLOWED_TAURI_SPAWN.get(rel, (0, ""))[0]
        if len(tauri_spawns) > max_tauri_spawns:
            errors.append(
                f"{rel}: bare tauri::async_runtime::spawn count {len(tauri_spawns)} (lines {tauri_spawns}) exceeds allowlist budget {max_tauri_spawns}"
            )

    # 6. Verify deny.toml contains no unreviewed advisory ignores.
    deny_toml = (ROOT / "deny.toml").read_text(encoding="utf-8")
    if not re.search(r"(?m)^\s*ignore\s*=\s*\[\s*\]\s*$", deny_toml):
        errors.append("deny.toml: [advisories] ignore must remain empty (`ignore = []`)")

    if errors:
        for err in errors:
            print(f"HARNESS HYGIENE ERROR: {err}", file=sys.stderr)
        return 1

    print(
        f"check_harness_hygiene: OK ({checked} files; {unsafe_total} unsafe_code documented <=1 block; "
        f"{allow_total} ratcheted allows; {spawn_total} tokio::spawn; "
        f"{thread_spawn_total} thread::spawn; {tauri_spawn_total} tauri::spawn)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
