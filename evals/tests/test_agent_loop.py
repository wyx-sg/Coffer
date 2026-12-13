"""Unit tests for the multi-turn function-calling agent loop and routing grader."""

from __future__ import annotations

import json
from typing import Any

from coffer.application.mcp.gateway_tool_search import TOOL_SEARCH_NAME
from evals._io import load_jsonl
from evals.agent_loop import ChatTurnResponse, ToolCallTurn, run_agent_episode
from evals.chat_clients import parse_raw_tool_calls
from evals.routing_eval import compare_routing_modes, run_routing_eval


class ScriptedChatClient:
    """Fake ``ChatClient`` replaying scripted turns while recording active ``tools``."""

    def __init__(self, turns: list[ChatTurnResponse]) -> None:
        self._turns = list(turns)
        self.seen_tool_names: list[set[str]] = []
        self.seen_messages: list[list[dict[str, Any]]] = []

    def complete(
        self,
        messages: list[dict[str, Any]],
        tools: list[dict[str, Any]],
        *,
        temperature: float,
    ) -> ChatTurnResponse:
        assert temperature >= 0.0
        self.seen_tool_names.append({t["function"]["name"] for t in tools})
        self.seen_messages.append(list(messages))
        return self._turns.pop(0)


def _call(name: str, args: dict[str, Any] | str, call_id: str = "c1") -> ChatTurnResponse:
    raw = args if isinstance(args, str) else json.dumps(args, ensure_ascii=False)
    return ChatTurnResponse(
        content="",
        tool_calls=(ToolCallTurn(call_id=call_id, name=name, raw_arguments=raw),),
        prompt_tokens=1200,
        completion_tokens=40,
    )


def test_parse_raw_tool_calls_preserves_unlisted_tool_invocations() -> None:
    raw = (
        '<tool_call>\n{"name": "account__freeze_account", '
        '"arguments": {"user_id": "u1", "reason": "risk"}}\n</tool_call>'
    )
    content, calls = parse_raw_tool_calls(raw)
    assert content == ""
    assert len(calls) == 1
    assert calls[0].name == "account__freeze_account"
    assert json.loads(calls[0].raw_arguments) == {"user_id": "u1", "reason": "risk"}


def test_warm_tool_succeeds_in_one_turn_with_valid_schema() -> None:
    catalog = load_jsonl("tool_search_catalog.jsonl")
    client = ScriptedChatClient(
        [_call("github__create_issue", {"owner": "wyx-sg", "repo": "Coffer", "title": "Bug"})]
    )
    ep = run_agent_episode(
        request="Open an issue in wyx-sg/Coffer titled Bug",
        expected_tool="github__create_issue",
        catalog=catalog,
        client=client,
        mode="tiered",
    )
    assert ep.correct is True
    assert ep.tool_matched is True
    assert ep.schema_valid is True
    assert ep.failure_mode is None
    assert ep.steps == 1
    assert ep.used_search is False
    assert len(client.seen_tool_names[0]) == 51


def test_cold_tool_searches_first_promotes_schema_and_succeeds_on_turn_2() -> None:
    catalog = load_jsonl("tool_search_catalog.jsonl")
    client = ScriptedChatClient(
        [
            _call(TOOL_SEARCH_NAME, {"query": "冻结账号 freeze account"}, call_id="s1"),
            _call(
                "account__freeze_account",
                {"user_id": "user_90311", "reason": "异常刷单"},
                call_id="s2",
            ),
        ]
    )
    ep = run_agent_episode(
        request="冻结违规账号 user_90311 - 原因写异常刷单",
        expected_tool="account__freeze_account",
        catalog=catalog,
        client=client,
        mode="tiered",
    )
    assert ep.correct is True
    assert ep.steps == 2
    assert ep.used_search is True
    assert ep.search_queries == ("冻结账号 freeze account",)
    assert "account__freeze_account" not in client.seen_tool_names[0]
    assert "account__freeze_account" in client.seen_tool_names[1]
    assert ep.prompt_tokens == 2400


def test_in_band_error_allows_self_correction_on_unknown_or_invalid_schema_call() -> None:
    catalog = load_jsonl("tool_search_catalog.jsonl")
    client = ScriptedChatClient(
        [
            # Turn 1: model guesses a non-existent tool name without searching.
            _call("account__ban_user", {"uid": "user_90311"}, call_id="t1"),
            # Turn 2: after in-band isError hint, model calls coffer__search_tools.
            _call(TOOL_SEARCH_NAME, {"query": "冻结账号"}, call_id="t2"),
            # Turn 3: model calls the real tool with valid arguments.
            _call(
                "account__freeze_account",
                {"user_id": "user_90311", "reason": "异常刷单"},
                call_id="t3",
            ),
        ]
    )
    ep = run_agent_episode(
        request="冻结违规账号 user_90311 - 原因写异常刷单",
        expected_tool="account__freeze_account",
        catalog=catalog,
        client=client,
        mode="tiered",
    )
    assert ep.correct is True
    assert ep.self_corrected is True
    assert ep.steps == 3
    assert ep.used_search is True


def test_missing_required_argument_is_flagged_as_schema_invalid_at_step_limit() -> None:
    catalog = load_jsonl("tool_search_catalog.jsonl")
    client = ScriptedChatClient([_call("account__freeze_account", {"user_id": "user_90311"})])
    ep = run_agent_episode(
        request="冻结账号 user_90311",
        expected_tool="account__freeze_account",
        catalog=catalog,
        client=client,
        mode="full",
        max_steps=1,
    )
    assert ep.tool_matched is True
    assert ep.schema_valid is False
    assert ep.correct is False
    assert ep.failure_mode == "schema_invalid"
    assert any("reason" in err for err in ep.schema_errors)
    assert len(client.seen_tool_names[0]) == 285


def test_failure_taxonomy_covers_wrong_unknown_malformed_prose_and_max_steps() -> None:
    catalog = load_jsonl("tool_search_catalog.jsonl")

    wrong = run_agent_episode(
        request="Create GitHub issue",
        expected_tool="github__create_issue",
        catalog=catalog,
        client=ScriptedChatClient(
            [_call("jira__create_issue", {"projectKey": "A", "summary": "B", "issueType": "Bug"})]
        ),
        max_steps=1,
    )
    assert wrong.failure_mode == "wrong_tool"

    unknown = run_agent_episode(
        request="Create GitHub issue",
        expected_tool="github__create_issue",
        catalog=catalog,
        client=ScriptedChatClient([_call("nonexistent__tool", {})]),
        max_steps=1,
    )
    assert unknown.failure_mode == "unknown_tool"

    malformed = run_agent_episode(
        request="Create GitHub issue",
        expected_tool="github__create_issue",
        catalog=catalog,
        client=ScriptedChatClient([_call("github__create_issue", "{not-json")]),
    )
    assert malformed.failure_mode == "malformed_json"

    no_call = run_agent_episode(
        request="Create GitHub issue",
        expected_tool="github__create_issue",
        catalog=catalog,
        client=ScriptedChatClient([ChatTurnResponse(content="Sure, done!", tool_calls=())]),
    )
    assert no_call.failure_mode == "no_tool_call"

    looped = run_agent_episode(
        request="Freeze user",
        expected_tool="account__freeze_account",
        catalog=catalog,
        client=ScriptedChatClient(
            [
                _call(TOOL_SEARCH_NAME, {"query": "freeze"}),
                _call(TOOL_SEARCH_NAME, {"query": "ban"}),
            ]
        ),
        max_steps=2,
    )
    assert looped.failure_mode == "max_steps_exceeded"


def test_run_routing_eval_and_ab_comparison_with_fake_client() -> None:
    cases = load_jsonl("tool_routing.jsonl")
    catalog = {t["name"]: t for t in load_jsonl("tool_search_catalog.jsonl")}

    def _minimal_valid_args(tool_name: str) -> dict[str, Any]:
        schema = catalog[tool_name].get("inputSchema") or {}
        props = schema.get("properties") or {}
        out: dict[str, Any] = {}
        for req in schema.get("required") or ():
            spec = props.get(req) or {}
            if spec.get("enum"):
                out[req] = spec["enum"][0]
            elif spec.get("type") == "integer":
                out[req] = 1
            elif spec.get("type") == "boolean":
                out[req] = True
            elif spec.get("type") == "array":
                out[req] = ["x"]
            elif spec.get("type") == "object":
                out[req] = {}
            else:
                out[req] = "val"
        return out

    class PerfectOracleClient:
        def complete(
            self,
            messages: list[dict[str, Any]],
            tools: list[dict[str, Any]],
            *,
            temperature: float,
        ) -> ChatTurnResponse:
            assert temperature >= 0.0
            user_req = next(m["content"] for m in messages if m["role"] == "user")
            target = next(c["expected_tool"] for c in cases if c["request"] == user_req)
            available = {t["function"]["name"] for t in tools}
            tok = 6500 if len(tools) < 100 else 36000
            if target in available:
                return ChatTurnResponse(
                    content="",
                    tool_calls=(
                        ToolCallTurn(
                            call_id="t1",
                            name=target,
                            raw_arguments=json.dumps(_minimal_valid_args(target)),
                        ),
                    ),
                    prompt_tokens=tok,
                    completion_tokens=30,
                )
            return ChatTurnResponse(
                content="",
                tool_calls=(
                    ToolCallTurn(
                        call_id="s1",
                        name=TOOL_SEARCH_NAME,
                        raw_arguments=json.dumps({"query": target.replace("__", " ")}),
                    ),
                ),
                prompt_tokens=tok,
                completion_tokens=20,
            )

    comp = compare_routing_modes(samples=2, client=PerfectOracleClient())
    assert comp is not None
    assert comp["tiered"]["primary"]["value"] == 1.0
    assert comp["tiered"]["secondary"]["pass^k"] == 1.0
    assert comp["tiered"]["secondary"]["cold_search_hop_rate"] == 1.0
    assert comp["delta"]["prompt_token_reduction"] > 0.65

    single = run_routing_eval(samples=1, client=PerfectOracleClient())
    assert single is not None
    assert single["n"] == len(cases)
