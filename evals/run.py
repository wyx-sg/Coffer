"""Eval runner: run the suites, print a scorecard, gate on regression vs baseline.

    python -m evals.run                   # deterministic suites (tool_search + tiering_budget)
    python -m evals.run --routing         # + multi-turn LLM tool-routing (tiered mode)
    python -m evals.run --compare-full    # + head-to-head A/B: 285 full catalogue vs tiered
    python -m evals.run --update-baseline # record current scores as the baseline

Exit code is non-zero if any gated suite regressed below ``baseline - tolerance``,
so the same command works as an on-demand and CI gate.
"""

from __future__ import annotations

import argparse
import json
import sys
from typing import Any

from evals._io import BASELINES
from evals.routing_eval import compare_routing_modes, run_routing_eval
from evals.tiering_budget_eval import run_tiering_budget_eval
from evals.tool_search_eval import run_tool_search_eval

# Per-suite regression tolerance. Deterministic suites (tool_search, tiering_budget)
# keep tight floors; LLM routing rides on stochastic sampling and gets more slack.
_TOLERANCE = {
    "routing": 0.10,
    "tool_search": 0.05,
    "tiering_budget": 0.03,
}
# Secondary metrics held to the same floor as the primary one.
_GATED_SECONDARY = {
    "tool_search": ("mrr",),
    "tiering_budget": ("server_coverage",),
}


def _baseline_path(suite: str):
    return BASELINES / f"{suite}.json"


def _load_baseline(suite: str) -> dict[str, Any] | None:
    path = _baseline_path(suite)
    return json.loads(path.read_text()) if path.exists() else None


def _gated_secondary(report: dict[str, Any]) -> dict[str, Any]:
    keys = _GATED_SECONDARY.get(report["suite"], ())
    gated = {k: v for k, v in report.get("secondary", {}).items() if k in keys}
    return {"secondary": gated} if gated else {}


def _save_baseline(report: dict[str, Any]) -> None:
    BASELINES.mkdir(exist_ok=True)
    suite = report["suite"]
    _baseline_path(suite).write_text(
        json.dumps(
            {
                "primary": report["primary"],
                **_gated_secondary(report),
                "tolerance": _TOLERANCE.get(suite, 0.05),
            },
            indent=2,
        )
        + "\n"
    )


def _evaluate(report: dict[str, Any], *, update: bool) -> bool:
    """Print one suite's result; return True if it passed the baseline gate."""
    suite, primary, n = report["suite"], report["primary"], report["n"]
    print(f"\n[{suite}] {primary['name']} = {primary['value']:.3f}  (n={n})")
    for key, val in report.get("secondary", {}).items():
        print(f"    {key}: {val}")

    if update:
        _save_baseline(report)
        print("    baseline updated.")
        return True

    baseline = _load_baseline(suite)
    if baseline is None:
        print("    no baseline yet — run with --update-baseline to record one.")
        return True
    tolerance = baseline.get("tolerance", 0.05)
    checks = [(primary["name"], primary["value"], baseline["primary"]["value"])]
    for key, floor_value in baseline.get("secondary", {}).items():
        checks.append((key, report.get("secondary", {}).get(key, 0.0), floor_value))
    passed = True
    for name, value, base in checks:
        floor = base - tolerance
        if value + 1e-9 < floor:
            print(
                f"    REGRESSION: {name} {value:.3f} < {floor:.3f} (baseline "
                f"{base:.3f} - tol {tolerance})"
            )
            passed = False
        else:
            print(f"    OK: {name} vs baseline {base:.3f} (floor {floor:.3f}).")
    return passed


def _print_comparison(comp: dict[str, Any]) -> None:
    full = comp["full"]
    tiered = comp["tiered"]
    delta = comp["delta"]
    print("\n=== A/B Comparison: Full 285-Tool Dump vs Coffer Tiered (Top-50 + search_tools) ===")
    print(
        f"  Full 285 tools : accuracy={full['primary']['value']:.3f}  "
        f"pass^k={full['secondary']['pass^k']:.3f}  "
        f"mean_prompt_tokens={full['secondary']['mean_prompt_tokens']}  "
        f"mean_latency_ms={full['secondary']['mean_latency_ms']}"
    )
    print(
        f"  Coffer Tiered  : accuracy={tiered['primary']['value']:.3f}  "
        f"pass^k={tiered['secondary']['pass^k']:.3f}  "
        f"mean_prompt_tokens={tiered['secondary']['mean_prompt_tokens']}  "
        f"mean_latency_ms={tiered['secondary']['mean_latency_ms']}"
    )
    print(
        f"  Delta          : accuracy_gain={delta['accuracy_gain']:+.3f}  "
        f"pass^k_gain={delta['pass_hat_k_gain']:+.3f}  "
        f"prompt_token_reduction={delta['prompt_token_reduction'] * 100:.1f}%  "
        f"latency_delta_ms={delta['latency_delta_ms']:+d}"
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Run Coffer eval suites.")
    parser.add_argument("--routing", action="store_true", help="also run multi-turn tool routing")
    parser.add_argument(
        "--compare-full",
        action="store_true",
        help="run A/B comparison: full 285-tool catalogue vs Coffer tiered routing",
    )
    parser.add_argument("--samples", type=int, default=3, help="samples k per routing case")
    parser.add_argument("--update-baseline", action="store_true", help="record current as baseline")
    parser.add_argument("--top-k", type=int, default=5)
    args = parser.parse_args(argv)

    reports: list[dict[str, Any]] = [
        run_tool_search_eval(top_k=args.top_k),
        run_tiering_budget_eval(top_k=args.top_k),
    ]

    if args.compare_full:
        comp = compare_routing_modes(samples=args.samples)
        if comp is None:
            print("\n[routing] skipped — no LLM endpoint reachable (set COFFER_EVAL_*).")
        else:
            reports.append(comp["tiered"])
            _print_comparison(comp)
    elif args.routing:
        routing = run_routing_eval(samples=args.samples)
        if routing is None:
            print("\n[routing] skipped — no LLM endpoint reachable (set COFFER_EVAL_*).")
        else:
            reports.append(routing)

    passed = all(_evaluate(r, update=args.update_baseline) for r in reports)
    print()
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
