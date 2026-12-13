"""Deterministic tests for the tiering context-budget eval suite."""

from __future__ import annotations

from evals._io import load_jsonl
from evals.tiering_budget_eval import (
    estimate_tokens,
    run_tiering_budget_eval,
    to_openai_tool,
)


def test_tiering_budget_cuts_turn1_tokens_by_over_75_percent_and_covers_every_server() -> None:
    report = run_tiering_budget_eval()
    assert report["suite"] == "tiering_budget"
    assert report["primary"]["name"] == "token_reduction_turn1"
    assert report["primary"]["value"] >= 0.75
    sec = report["secondary"]
    assert sec["catalog_tools"] == 285
    assert sec["servers"] == 22
    assert sec["server_coverage"] == 1.0
    assert sec["listed_tools"] == 51  # 50 upstream + coffer__search_tools
    assert sec["hidden_tools"] == 235
    assert sec["tiered_turn1_tokens"] < sec["full_turn1_tokens"] * 0.25
    # Even a 2-turn cold discovery hop stays well under a single 285-tool dump.
    assert sec["cold_2turn_cumulative_tokens"] < sec["full_turn1_tokens"]
    assert sec["token_reduction_cold_vs_full_1turn"] >= 0.40


def test_every_routing_case_targets_a_real_catalog_tool_and_balances_warm_and_cold() -> None:
    catalog = {t["name"] for t in load_jsonl("tool_search_catalog.jsonl")}
    cases = load_jsonl("tool_routing.jsonl")
    assert len(cases) >= 24
    for case in cases:
        assert case["expected_tool"] in catalog
        assert case["tier"] in ("warm", "cold")
    warm = [c for c in cases if c["tier"] == "warm"]
    cold = [c for c in cases if c["tier"] == "cold"]
    assert len(warm) >= 12
    assert len(cold) >= 12


def test_to_openai_tool_and_cjk_token_estimator() -> None:
    wire = to_openai_tool(
        {
            "name": "account__freeze_account",
            "description": "冻结违规账号",
            "inputSchema": {
                "type": "object",
                "properties": {"user_id": {"type": "string"}},
                "required": ["user_id"],
            },
        }
    )
    assert wire["type"] == "function"
    assert wire["function"]["name"] == "account__freeze_account"
    assert wire["function"]["parameters"]["required"] == ["user_id"]
    assert estimate_tokens("冻结违规账号") >= 4
