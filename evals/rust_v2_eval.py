#!/usr/bin/env python3
"""Black-box evaluation harness for Axrel v2 Rust binary.

Zero Python `from axrel...` imports: drives the compiled Rust `axrel` binary
over its real Unix Domain Socket against the 285-tool catalog and computes:
  1. Top-3 discovery recall (CJK + English) via `axrel tool search --json`
  2. Real CLI-over-UDS p50 latency (ms)
  3. 5-turn mixed-session Equivalent Uncached Token Cost comparing:
     - mcp-full-285  (all 285 schemas every turn)
     - mcp-tiering-50 (top-50 + Turn-2 dynamic promotion cache invalidation)
     - cli-first-2hop (constant ~80-token axrel-guide skill + on-demand CLI)
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
CATALOG_PATH = ROOT / "evals" / "datasets" / "tool_search_catalog.jsonl"
SEARCH_PATH = ROOT / "evals" / "datasets" / "tool_search.jsonl"


def resolve_axrel_bin(cli_bin: str | None) -> pathlib.Path:
    if cli_bin:
        return pathlib.Path(cli_bin).expanduser().resolve()
    env_bin = os.environ.get("AXREL_BIN", "").strip()
    if env_bin:
        return pathlib.Path(env_bin).expanduser().resolve()
    debug_bin = ROOT / "target" / "debug" / "axrel"
    if debug_bin.exists():
        return debug_bin
    return ROOT / "target" / "release" / "axrel"

CACHE_WRITE_MULT = 1.25
CACHE_READ_MULT = 0.10


def est_tokens(text: str) -> int:
    return max(1, len(text) // 4)


def _toml_inline(value: object) -> str:
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, (int, float)):
        return str(value)
    if isinstance(value, str):
        return json.dumps(value, ensure_ascii=False)
    if isinstance(value, list):
        return "[" + ", ".join(_toml_inline(item) for item in value) + "]"
    if isinstance(value, dict):
        parts = [f"{json.dumps(str(k))} = {_toml_inline(v)}" for k, v in value.items()]
        return "{ " + ", ".join(parts) + " }"
    return json.dumps(str(value), ensure_ascii=False)


def write_catalog_as_toml(catalog: list[dict], http_tools_dir: pathlib.Path) -> int:
    http_tools_dir.mkdir(parents=True, exist_ok=True)
    grouped: dict[str, list[dict]] = {}
    for item in catalog:
        full_name = item.get("name", "")
        if "__" in full_name:
            group, tool_name = full_name.split("__", 1)
        elif ":" in full_name:
            group, tool_name = full_name.split(":", 1)
        else:
            group, tool_name = "default", full_name
        grouped.setdefault(group, []).append(
            {
                "name": tool_name,
                "description": item.get("description", ""),
                "input_schema": item.get("inputSchema"),
            }
        )

    for group, tools in grouped.items():
        lines = [
            "[group]",
            f"name = {json.dumps(group)}",
            'base_url = "https://eval.local"',
            "",
        ]
        for t in tools:
            lines.extend(
                [
                    "[[tool]]",
                    f"name = {json.dumps(t['name'])}",
                    'method = "GET"',
                    'path = "/eval"',
                    f"description = {json.dumps(t['description'], ensure_ascii=False)}",
                ]
            )
            if t.get("input_schema") is not None:
                lines.append(f"input_schema = {_toml_inline(t['input_schema'])}")
            lines.append("")
        (http_tools_dir / f"{group}.toml").write_text("\n".join(lines), encoding="utf-8")
    return len(catalog)


def equivalent_5_turn_cost(
    schema_tokens: int,
    *,
    invalidates_cache_on_turn5: bool = False,
    on_demand_search_tokens: int = 0,
) -> float:
    """Model a 5-turn mixed coding session (4 non-tool turns + 1 tool turn)."""
    # Turn 1 writes prefix to Prompt Cache; Turns 2-4 read from cache.
    cost = schema_tokens * CACHE_WRITE_MULT + 3 * (schema_tokens * CACHE_READ_MULT)
    if invalidates_cache_on_turn5:
        cost += (schema_tokens + 600) * CACHE_WRITE_MULT
    else:
        cost += schema_tokens * CACHE_READ_MULT + on_demand_search_tokens
    return round(cost, 1)


def main() -> int:
    parser = argparse.ArgumentParser(description="Black-box Axrel v2 ToolSearch eval")
    parser.add_argument(
        "--bin",
        dest="bin_path",
        default=None,
        help="Path to axrel binary (or set AXREL_BIN)",
    )
    args = parser.parse_args()
    axrel_bin = resolve_axrel_bin(args.bin_path)
    if not axrel_bin.exists():
        print(f"ERROR: build `{axrel_bin}` first (`cargo build`)", file=sys.stderr)
        return 1

    catalog = [json.loads(line) for line in CATALOG_PATH.read_text(encoding="utf-8").splitlines() if line.strip()]
    queries = [json.loads(line) for line in SEARCH_PATH.read_text(encoding="utf-8").splitlines() if line.strip()]

    full_schema_tokens = sum(est_tokens(json.dumps(t)) for t in catalog)
    tier50_schema_tokens = sum(est_tokens(json.dumps(t)) for t in catalog[:50])
    guide_src = (ROOT / "crates" / "axrel-infra" / "src" / "axrel_guide.rs").read_text(encoding="utf-8")
    cli_guide_tokens = est_tokens(guide_src)
    # Extract just the markdown body if the constant exists so we measure the real prompt prefix.
    if 'r#"' in guide_src and '"#' in guide_src:
        body = guide_src.split('r#"', 1)[1].rsplit('"#', 1)[0]
        cli_guide_tokens = est_tokens(body)

    with tempfile.TemporaryDirectory(prefix="axrel-v2-eval-") as tmp:
        env = os.environ.copy()
        env["HOME"] = tmp
        http_tools_dir = pathlib.Path(tmp) / ".axrel-v2" / "vault" / "http-tools"
        count = write_catalog_as_toml(catalog, http_tools_dir)

        daemon = subprocess.Popen(
            [str(axrel_bin), "daemon"],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            candidate_socks = [
                pathlib.Path(tmp) / ".axrel-v2" / "run" / "agent.sock",
                pathlib.Path(tmp) / ".axrel-v2" / "run" / "daemon.sock",
                pathlib.Path(tmp) / ".axrel" / "run" / "agent.sock",
                pathlib.Path(tmp) / ".axrel" / "run" / "daemon.sock",
            ]
            sock_ready = False
            for _ in range(120):
                if daemon.poll() is not None:
                    err_out = daemon.stderr.read() if daemon.stderr else ""
                    raise RuntimeError(f"axrel daemon exited early ({daemon.returncode}): {err_out}")
                if any(s.exists() for s in candidate_socks):
                    sock_ready = True
                    break
                time.sleep(0.025)
            if not sock_ready:
                raise RuntimeError("timed out waiting for axrel daemon socket")

            hits_at_3 = 0
            cjk_total = 0
            cjk_hits = 0
            en_total = 0
            en_hits = 0
            latencies_ms: list[float] = []
            search_response_tokens: list[int] = []
            for q in queries:
                expected_raw = q.get("expected_tool") or q.get("expected") or []
                if isinstance(expected_raw, str):
                    expected_list = [expected_raw]
                else:
                    expected_list = list(expected_raw)
                expected_uids = {item.replace("__", ":", 1) for item in expected_list}
                t0 = time.perf_counter()
                proc = subprocess.run(
                    [str(axrel_bin), "tool", "search", q["query"], "--limit", "3", "--json"],
                    env=env,
                    capture_output=True,
                    text=True,
                    check=True,
                )
                latencies_ms.append((time.perf_counter() - t0) * 1000.0)
                search_response_tokens.append(est_tokens(proc.stdout))
                data = json.loads(proc.stdout)
                returned = {h["name"] for h in data.get("hits", [])}
                is_cjk = any("\u4e00" <= ch <= "\u9fff" for ch in q["query"])
                if is_cjk:
                    cjk_total += 1
                else:
                    en_total += 1
                if expected_uids & returned:
                    hits_at_3 += 1
                    if is_cjk:
                        cjk_hits += 1
                    else:
                        en_hits += 1
        finally:
            daemon.terminate()
            daemon.wait(timeout=5)

    recall3 = (hits_at_3 / len(queries)) * 100.0 if queries else 0.0
    cjk_recall = (cjk_hits / cjk_total) * 100.0 if cjk_total else 100.0
    en_recall = (en_hits / en_total) * 100.0 if en_total else 100.0
    p50_ms = statistics.median(latencies_ms) if latencies_ms else 0.0
    avg_search_tokens = round(statistics.mean(search_response_tokens)) if search_response_tokens else 0

    cost_full = equivalent_5_turn_cost(full_schema_tokens)
    cost_tier = equivalent_5_turn_cost(tier50_schema_tokens, invalidates_cache_on_turn5=True)
    cost_cli = equivalent_5_turn_cost(cli_guide_tokens, on_demand_search_tokens=avg_search_tokens)

    report = {
        "catalog_tools": count,
        "queries_evaluated": len(queries),
        "rust_bm25_recall_at_3_pct": round(recall3, 1),
        "cjk_recall_at_3_pct": round(cjk_recall, 1),
        "en_recall_at_3_pct": round(en_recall, 1),
        "cli_over_uds_p50_ms": round(p50_ms, 2),
        "measured_avg_search_response_tokens": avg_search_tokens,
        "turn1_schema_tokens": {
            "mcp_full_285": full_schema_tokens,
            "mcp_tiering_50": tier50_schema_tokens,
            "cli_first_2hop": cli_guide_tokens,
        },
        "mixed_5turn_equivalent_uncached_cost": {
            "mcp_full_285": cost_full,
            "mcp_tiering_50": cost_tier,
            "cli_first_2hop": cost_cli,
            "cli_vs_full_savings_pct": round((1.0 - cost_cli / cost_full) * 100.0, 1),
            "cli_vs_tiering_savings_pct": round((1.0 - cost_cli / cost_tier) * 100.0, 1),
        },
    }
    print(json.dumps(report, indent=2))
    min_recall = 85.0
    if recall3 < min_recall:
        print(
            f"EVAL GATE FAILED: Recall@3 {recall3:.1f}% < {min_recall:.1f}%",
            file=sys.stderr,
        )
        return 1
    if cjk_total and cjk_recall < 75.0:
        print(f"EVAL GATE FAILED: CJK Recall@3 {cjk_recall:.1f}% < 75.0%", file=sys.stderr)
        return 1
    if en_total and en_recall < 80.0:
        print(f"EVAL GATE FAILED: EN Recall@3 {en_recall:.1f}% < 80.0%", file=sys.stderr)
        return 1
    if p50_ms > 250.0:
        print(f"EVAL GATE FAILED: CLI-over-UDS p50 {p50_ms:.2f}ms > 250ms", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
