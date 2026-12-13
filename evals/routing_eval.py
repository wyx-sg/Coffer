"""Multi-turn tool-routing eval over Coffer's 285-tool aggregated catalogue.

Drives a pluggable LLM through ``evals.agent_loop.run_agent_episode`` against
``datasets/tool_search_catalog.jsonl`` (285 upstream tools across 22 servers) and
``datasets/tool_routing.jsonl`` (30 argument-bearing English & Chinese requests,
split evenly across warm listed tools and cold hidden tools).

Each case is sampled ``k`` times (default 3) and graded on BOTH choosing the
right upstream tool and emitting arguments that pass Coffer's JSON Schema
validator (``coffer.domain.mcp.json_schema.validate``). Reports:

* **accuracy** — mean correctness across all ``n * k`` episodes;
* **pass^k** — fraction of cases right on *every* attempt (production reliability);
* **pass@k** — fraction of cases right at least once;
* **tool_selection_accuracy** / **schema_valid_rate** — disentangles routing errors
  from argument-schema hallucinations;
* **warm_accuracy** / **cold_accuracy** — listed 1-turn slice vs unlisted 2-turn
  ``coffer__search_tools`` discovery;
* **mean_prompt_tokens** / **mean_latency_ms** / **failure_modes** — cost, speed
  and failure taxonomy for A/B comparison against ``mode="full"`` (dump-all 285 tools).
"""

from __future__ import annotations

import os
import urllib.error
from collections import Counter
from dataclasses import dataclass
from typing import Any

from evals._io import load_jsonl
from evals.agent_loop import (
    ChatClient,
    EpisodeResult,
    OllamaChatClient,
    OpenAICompatibleChatClient,
    RoutingMode,
    run_agent_episode,
)


@dataclass(frozen=True)
class ModelSpec:
    """Where to send ``/v1/chat/completions`` requests and how to authenticate."""

    provider: str  # "ollama" | "openai"
    model: str
    base_url: str
    api_key: str | None = None


def _resolve_model() -> ModelSpec:
    """Build the model spec from ``COFFER_EVAL_*`` env vars (Ollama defaults)."""
    provider = os.environ.get("COFFER_EVAL_PROVIDER", "ollama").lower()
    model = os.environ.get("COFFER_EVAL_MODEL") or os.environ.get("OLLAMA_MODEL", "qwen2.5:7b")
    default_base = "http://localhost:11434" if provider == "ollama" else "https://api.openai.com"
    base_url = (
        os.environ.get("COFFER_EVAL_BASE_URL") or os.environ.get("OLLAMA_URL") or default_base
    ).rstrip("/")
    return ModelSpec(
        provider=provider,
        model=model,
        base_url=base_url,
        api_key=os.environ.get("COFFER_EVAL_API_KEY"),
    )


def parse_tool_choice(response: str, valid_names: list[str]) -> str | None:
    """Extract a valid tool name from a free-form text response (fallback parser).

    Returns the valid tool whose name appears earliest in ``response``
    (case-insensitive), or ``None`` if no known tool is mentioned. Longer names
    win ties so ``fetch_all`` is not shadowed by ``fetch``.
    """
    text = response.lower()
    best: tuple[int, int, str] | None = None
    for name in valid_names:
        pos = text.find(name.lower())
        if pos == -1:
            continue
        candidate = (pos, -len(name), name)
        if best is None or candidate < best:
            best = candidate
    return best[2] if best else None


def aggregate_routing(cases: list[dict[str, Any]], *, samples: int) -> dict[str, float]:
    """Aggregate per-case results into accuracy / pass^k / pass@k (pure)."""
    n = len(cases)
    total = n * samples
    correct = sum(int(c["correct_count"]) for c in cases)
    return {
        "accuracy": round(correct / total, 4) if total else 0.0,
        "pass^k": round(sum(1 for c in cases if c["correct_count"] == samples) / n, 4)
        if n
        else 0.0,
        "pass@k": round(sum(1 for c in cases if c["correct_count"] >= 1) / n, 4) if n else 0.0,
    }


def _summarize_episodes(
    cases: list[dict[str, Any]], episodes: list[EpisodeResult], *, samples: int
) -> dict[str, Any]:
    total = len(episodes)
    if total == 0:
        return {}
    failures = Counter(ep.failure_mode for ep in episodes if ep.failure_mode is not None)
    warm = [c for c in cases if c.get("tier") == "warm"]
    cold = [c for c in cases if c.get("tier") == "cold"]
    warm_acc = (
        round(sum(int(c["correct_count"]) for c in warm) / (len(warm) * samples), 4)
        if warm and samples
        else 0.0
    )
    cold_acc = (
        round(sum(int(c["correct_count"]) for c in cold) / (len(cold) * samples), 4)
        if cold and samples
        else 0.0
    )
    cold_eps = [ep for c in cold for ep in c.get("_episodes", ())]
    cold_search_rate = (
        round(sum(1 for ep in cold_eps if ep.used_search) / len(cold_eps), 4) if cold_eps else 0.0
    )
    return {
        "tool_selection_accuracy": round(sum(1 for ep in episodes if ep.tool_matched) / total, 4),
        "schema_valid_rate": round(
            sum(1 for ep in episodes if ep.tool_matched and ep.schema_valid)
            / max(1, sum(1 for ep in episodes if ep.tool_matched)),
            4,
        ),
        "warm_accuracy": warm_acc,
        "cold_accuracy": cold_acc,
        "cold_search_hop_rate": cold_search_rate,
        "mean_steps": round(sum(ep.steps for ep in episodes) / total, 2),
        "mean_prompt_tokens": round(sum(ep.prompt_tokens for ep in episodes) / total),
        "mean_latency_ms": round(sum(ep.latency_ms for ep in episodes) / total),
        "failure_modes": dict(sorted(failures.items())),
    }


def run_routing_eval(
    *,
    mode: RoutingMode = "tiered",
    samples: int = 3,
    temperature: float = 0.2,
    timeout: float = 240.0,
    client: ChatClient | None = None,
) -> dict[str, Any] | None:
    """Run the multi-turn tool-routing suite; return scorecard dict, or None if unreachable."""
    spec = _resolve_model()
    if client is not None:
        active_client: ChatClient = client
    elif spec.provider == "ollama":
        active_client = OllamaChatClient(
            base_url=spec.base_url,
            model=spec.model,
            timeout=timeout,
        )
    else:
        active_client = OpenAICompatibleChatClient(
            base_url=spec.base_url,
            model=spec.model,
            api_key=spec.api_key,
            timeout=timeout,
        )
    catalog = load_jsonl("tool_search_catalog.jsonl")
    cases = load_jsonl("tool_routing.jsonl")

    case_reports: list[dict[str, Any]] = []
    all_episodes: list[EpisodeResult] = []

    for case in cases:
        episodes: list[EpisodeResult] = []
        for _ in range(samples):
            try:
                ep = run_agent_episode(
                    request=case["request"],
                    expected_tool=case["expected_tool"],
                    catalog=catalog,
                    client=active_client,
                    mode=mode,
                    temperature=temperature,
                )
            except (urllib.error.URLError, TimeoutError, ConnectionError, OSError):
                return None
            episodes.append(ep)
            all_episodes.append(ep)

        correct_count = sum(1 for ep in episodes if ep.correct)
        case_reports.append(
            {
                "request": case["request"],
                "expected": case["expected_tool"],
                "tier": case.get("tier", "unknown"),
                "choices": [ep.chosen_tool for ep in episodes],
                "used_search": [ep.used_search for ep in episodes],
                "failure_modes": [ep.failure_mode for ep in episodes],
                "correct_count": correct_count,
                "_episodes": episodes,
            }
        )

    agg = aggregate_routing(case_reports, samples=samples)
    extra = _summarize_episodes(case_reports, all_episodes, samples=samples)
    for row in case_reports:
        row.pop("_episodes", None)

    suite_name = "routing" if mode == "tiered" else "routing_full_catalog"
    return {
        "suite": suite_name,
        "primary": {"name": "accuracy", "value": agg["accuracy"]},
        "secondary": {
            "mode": mode,
            "provider": spec.provider,
            "model": spec.model,
            "samples": samples,
            "pass^k": agg["pass^k"],
            "pass@k": agg["pass@k"],
            **extra,
        },
        "n": len(case_reports),
        "cases": case_reports,
    }


def compare_routing_modes(
    *,
    samples: int = 3,
    temperature: float = 0.2,
    timeout: float = 240.0,
    client: ChatClient | None = None,
) -> dict[str, Any] | None:
    """Run ``mode='full'`` (285 tools) vs ``mode='tiered'`` (Top-50 + search_tools) head-to-head."""
    tiered = run_routing_eval(
        mode="tiered", samples=samples, temperature=temperature, timeout=timeout, client=client
    )
    if tiered is None:
        return None
    full = run_routing_eval(
        mode="full", samples=samples, temperature=temperature, timeout=timeout, client=client
    )
    if full is None:
        return None
    full_tok = int(full["secondary"].get("mean_prompt_tokens") or 1)
    tiered_tok = int(tiered["secondary"].get("mean_prompt_tokens") or 0)
    return {
        "tiered": tiered,
        "full": full,
        "delta": {
            "accuracy_gain": round(tiered["primary"]["value"] - full["primary"]["value"], 4),
            "pass_hat_k_gain": round(
                tiered["secondary"]["pass^k"] - full["secondary"]["pass^k"], 4
            ),
            "prompt_token_reduction": round(1.0 - (tiered_tok / max(1, full_tok)), 4),
            "latency_delta_ms": int(tiered["secondary"]["mean_latency_ms"])
            - int(full["secondary"]["mean_latency_ms"]),
        },
    }


__all__ = [
    "ModelSpec",
    "aggregate_routing",
    "compare_routing_modes",
    "parse_tool_choice",
    "run_routing_eval",
]
