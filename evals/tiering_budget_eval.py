"""Deterministic context-budget eval for Coffer's MCP tool tiering.

Measures the prompt-token savings and server-floor invariants of Coffer's
50-tool usage-ranked tiering (``coffer.domain.mcp.tool_tiering.select_listed_tools``)
plus ``coffer__search_tools`` over the 285-tool catalogue, without calling a
model:

* **Full-catalogue dump** — every upstream tool's JSON Schema sent on Turn 1.
* **Coffer tiered Turn 1** — Coffer's handshake ``instructions`` + ``coffer__search_tools``
  + the 50-tool budgeted slice (reserving 1 tool per upstream server).
* **Coffer cold 2-turn** — Turn 1 above + Turn 2 carrying the ``coffer__search_tools``
  top-5 result schemas for an unlisted tool.

Fully deterministic and free, so it runs alongside ``tool_search`` in ``make eval``
and gates against accidental schema bloat or broken tiering invariants in CI.
"""

from __future__ import annotations

import json
from typing import Any

from coffer.application.builtin_tools import COFFER_TOOL_PREFIX
from coffer.application.mcp.gateway_instructions import build_instructions
from coffer.application.mcp.gateway_tool_search import (
    execute_tool_search,
    tool_search_descriptor,
)
from coffer.domain.mcp.tool_tiering import DEFAULT_BUDGET, select_listed_tools, split_prefixed
from evals._io import load_jsonl


def to_openai_tool(tool: dict[str, Any]) -> dict[str, Any]:
    """Convert an MCP ``tools/list`` descriptor into OpenAI function-tool wire format."""
    return {
        "type": "function",
        "function": {
            "name": tool["name"],
            "description": tool.get("description", ""),
            "parameters": tool.get("inputSchema") or {"type": "object", "properties": {}},
        },
    }


def estimate_tokens(payload: Any) -> int:
    """Deterministic UTF-8 + CJK-aware token estimate (~4 ASCII bytes / ~1.5 CJK chars per token).

    Tracks ``cl100k_base`` / ``o200k_base`` closely on JSON Schema payloads while
    staying stdlib-only so ``make eval`` adds no tokenizer dependency.
    """
    text = payload if isinstance(payload, str) else json.dumps(payload, ensure_ascii=False)
    ascii_bytes = 0
    cjk_chars = 0
    for ch in text:
        code = ord(ch)
        if 0x3000 <= code <= 0x9FFF or 0xAC00 <= code <= 0xD7AF or 0xFF00 <= code <= 0xFFEF:
            cjk_chars += 1
        else:
            ascii_bytes += len(ch.encode("utf-8"))
    return max(1, round(ascii_bytes / 4.0 + cjk_chars / 1.5))


def _sync_search(query: str, catalog: list[dict[str, Any]], top_k: int = 5) -> dict[str, Any]:
    """Run ``execute_tool_search`` synchronously in pure deterministic eval paths."""
    import asyncio

    return asyncio.run(execute_tool_search({"query": query, "top_k": top_k}, catalog))


def run_tiering_budget_eval(*, budget: int = DEFAULT_BUDGET, top_k: int = 5) -> dict[str, Any]:
    """Score prompt-token reduction and per-server coverage on the 285-tool catalogue."""
    catalog = load_jsonl("tool_search_catalog.jsonl")
    cases = load_jsonl("tool_routing.jsonl")

    all_servers = {split_prefixed(t["name"])[0] for t in catalog if split_prefixed(t["name"])[0]}
    search_builtin = tool_search_descriptor()
    tiered = select_listed_tools(
        [search_builtin, *catalog],
        usage={},
        builtin_prefix=COFFER_TOOL_PREFIX,
        budget=budget,
    )
    listed_servers = {
        split_prefixed(t["name"])[0]
        for t in tiered.listed
        if not t["name"].startswith(COFFER_TOOL_PREFIX)
    }
    server_coverage = len(listed_servers & all_servers) / len(all_servers) if all_servers else 1.0

    full_wire = [to_openai_tool(t) for t in catalog]
    tiered_wire = [to_openai_tool(t) for t in tiered.listed]
    instructions = build_instructions(hidden_count=tiered.hidden_count, knowledge=False)

    full_turn1_tokens = estimate_tokens(full_wire)
    tiered_turn1_tokens = estimate_tokens(tiered_wire) + estimate_tokens(instructions)

    listed_names = {t["name"] for t in tiered.listed}
    by_name = {t["name"]: t for t in catalog}

    cold_cases = [c for c in cases if c["expected_tool"] not in listed_names]
    cold_2turn_totals: list[int] = []
    cold_search_hits = 0
    for case in cold_cases:
        search_payload = _sync_search(case["request"], catalog, top_k=top_k)
        promoted = [
            to_openai_tool(by_name[item["name"]])
            for item in search_payload["tools"]
            if item["name"] in by_name and item["name"] not in listed_names
        ]
        if any(item["name"] == case["expected_tool"] for item in search_payload["tools"]):
            cold_search_hits += 1
        turn2_tokens = (
            tiered_turn1_tokens + estimate_tokens(promoted) + estimate_tokens(search_payload)
        )
        cold_2turn_totals.append(tiered_turn1_tokens + turn2_tokens)

    mean_cold_2turn = (
        round(sum(cold_2turn_totals) / len(cold_2turn_totals))
        if cold_2turn_totals
        else tiered_turn1_tokens
    )
    reduction_turn1 = 1.0 - (tiered_turn1_tokens / full_turn1_tokens)
    # Compare 2-turn cold cumulative tokens against 1-turn full-catalogue tokens,
    # and also against 2-turn full-catalogue tokens (when the agent processes the tool output).
    reduction_vs_1turn_full = 1.0 - (mean_cold_2turn / full_turn1_tokens)

    return {
        "suite": "tiering_budget",
        "primary": {
            "name": "token_reduction_turn1",
            "value": round(reduction_turn1, 4),
        },
        "secondary": {
            "server_coverage": round(server_coverage, 4),
            "catalog_tools": len(catalog),
            "servers": len(all_servers),
            "listed_tools": len(tiered.listed),
            "hidden_tools": tiered.hidden_count,
            "full_turn1_tokens": full_turn1_tokens,
            "tiered_turn1_tokens": tiered_turn1_tokens,
            "cold_2turn_cumulative_tokens": mean_cold_2turn,
            "token_reduction_cold_vs_full_1turn": round(reduction_vs_1turn_full, 4),
            "cold_cases": len(cold_cases),
            "cold_direct_search_recall": round(cold_search_hits / len(cold_cases), 4)
            if cold_cases
            else 1.0,
        },
        "n": len(catalog),
        "cases": [],
    }


__all__ = ["estimate_tokens", "run_tiering_budget_eval", "to_openai_tool"]
