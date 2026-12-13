"""Framework-free multi-turn function-calling agent loop for tool-routing evals.

Exercises the two ways an LLM agent interacts with an aggregated 285-tool MCP
catalogue through standard function-calling turns:

* ``mode="tiered"`` — Coffer's production design: handshake ``instructions`` +
  ``coffer__search_tools`` + the 50-tool slice from ``select_listed_tools``.
  When the model calls ``coffer__search_tools``, the loop executes Coffer's real
  ``execute_tool_search``, appends the ``role="tool"`` result, and dynamically
  promotes the returned upstream schemas into ``tools`` for the follow-up turn.
* ``mode="full"`` — Dump-all baseline: all 285 upstream tool schemas passed in
  ``tools`` on Turn 1 with no search tool.

Mirrors Coffer's real MCP Gateway in-band error contract: when a tool call names
an unknown tool or fails ``coffer.domain.mcp.json_schema.validate`` before
``max_steps`` is exhausted, the gateway returns an ``isError`` tool result so
the model can self-correct (e.g. by searching via ``coffer__search_tools`` or
fixing a parameter name).
"""

from __future__ import annotations

import asyncio
import json
import time
import urllib.error
from dataclasses import dataclass, field
from typing import Any, Literal

from coffer.application.builtin_tools import COFFER_TOOL_PREFIX
from coffer.application.mcp.gateway_instructions import build_instructions
from coffer.application.mcp.gateway_tool_search import (
    TOOL_SEARCH_NAME,
    execute_tool_search,
    tool_search_descriptor,
)
from coffer.domain.mcp import json_schema
from coffer.domain.mcp.tool_tiering import DEFAULT_BUDGET, select_listed_tools
from evals.chat_clients import (
    ChatClient,
    ChatTurnResponse,
    OllamaChatClient,
    OpenAICompatibleChatClient,
    ToolCallTurn,
)
from evals.tiering_budget_eval import estimate_tokens, to_openai_tool

RoutingMode = Literal["tiered", "full"]


@dataclass(frozen=True)
class EpisodeResult:
    """Outcome of one multi-turn tool-routing episode."""

    chosen_tool: str | None
    tool_matched: bool
    schema_valid: bool
    correct: bool
    failure_mode: str | None
    steps: int
    used_search: bool
    self_corrected: bool = False
    search_queries: tuple[str, ...] = ()
    prompt_tokens: int = 0
    completion_tokens: int = 0
    latency_ms: int = 0
    schema_errors: tuple[str, ...] = field(default_factory=tuple)


def _system_prompt(mode: RoutingMode, *, hidden_count: int) -> str:
    if mode == "full":
        return (
            "You are an AI agent connected to an MCP tool gateway. "
            "Fulfill the user's request by calling the single most appropriate tool "
            "whose exact operation matches the request, extracting all required "
            "arguments from the user's text without inventing values."
        )
    handshake = build_instructions(hidden_count=hidden_count, knowledge=False)
    return (
        f"{handshake}\n\n"
        "Fulfill the user's request by calling the single upstream tool whose exact "
        "operation (read vs create/update/delete/action) matches the request, extracting "
        "all required arguments from the user's text without inventing values. "
        "IMPORTANT: Each server currently shows only a partial slice of its tools. If no "
        "listed tool performs the EXACT requested operation, do NOT substitute a different "
        f"tool — call `{TOOL_SEARCH_NAME}` first to discover the unlisted tool and its "
        "inputSchema, then call that tool."
    )


def _append_tool_exchange(
    messages: list[dict[str, Any]],
    *,
    content: str,
    call: ToolCallTurn,
    tool_output: dict[str, Any],
) -> None:
    messages.append(
        {
            "role": "assistant",
            "content": content or None,
            "tool_calls": [
                {
                    "id": call.call_id,
                    "type": "function",
                    "function": {"name": call.name, "arguments": call.raw_arguments},
                }
            ],
        }
    )
    messages.append(
        {
            "role": "tool",
            "tool_call_id": call.call_id,
            "content": json.dumps(tool_output, ensure_ascii=False),
        }
    )


def run_agent_episode(
    *,
    request: str,
    expected_tool: str,
    catalog: list[dict[str, Any]],
    client: ChatClient,
    mode: RoutingMode = "tiered",
    budget: int = DEFAULT_BUDGET,
    usage: dict[tuple[str, str], int] | None = None,
    max_steps: int = 4,
    temperature: float = 0.0,
) -> EpisodeResult:
    """Execute one multi-turn tool-calling episode and grade tool + schema validity."""
    by_name = {str(t["name"]): t for t in catalog}
    if mode == "tiered":
        tiered = select_listed_tools(
            [tool_search_descriptor(), *catalog],
            usage or {},
            builtin_prefix=COFFER_TOOL_PREFIX,
            budget=budget,
        )
        active_by_name = {str(t["name"]): t for t in tiered.listed}
        hidden_count = tiered.hidden_count
    else:
        active_by_name = dict(by_name)
        hidden_count = 0

    messages: list[dict[str, Any]] = [
        {"role": "system", "content": _system_prompt(mode, hidden_count=hidden_count)},
        {"role": "user", "content": request},
    ]

    total_prompt_tokens = 0
    total_completion_tokens = 0
    search_queries: list[str] = []
    had_recoverable_error = False
    t0 = time.monotonic()

    for step in range(1, max_steps + 1):
        wire_tools = [to_openai_tool(t) for t in active_by_name.values()]
        try:
            turn = client.complete(messages, wire_tools, temperature=temperature)
        except urllib.error.HTTPError as exc:
            if exc.code == 400:
                return EpisodeResult(
                    chosen_tool=None,
                    tool_matched=False,
                    schema_valid=False,
                    correct=False,
                    failure_mode="provider_http_400",
                    steps=step,
                    used_search=bool(search_queries),
                    self_corrected=had_recoverable_error,
                    search_queries=tuple(search_queries),
                    prompt_tokens=total_prompt_tokens
                    + estimate_tokens({"m": messages, "t": wire_tools}),
                    completion_tokens=total_completion_tokens,
                    latency_ms=int((time.monotonic() - t0) * 1000),
                )
            raise

        step_prompt = (
            turn.prompt_tokens
            if turn.prompt_tokens is not None
            else estimate_tokens({"messages": messages, "tools": wire_tools})
        )
        step_completion = (
            turn.completion_tokens
            if turn.completion_tokens is not None
            else estimate_tokens(turn.content)
        )
        total_prompt_tokens += step_prompt
        total_completion_tokens += step_completion

        if not turn.tool_calls:
            return EpisodeResult(
                chosen_tool=None,
                tool_matched=False,
                schema_valid=False,
                correct=False,
                failure_mode="no_tool_call",
                steps=step,
                used_search=bool(search_queries),
                self_corrected=had_recoverable_error,
                search_queries=tuple(search_queries),
                prompt_tokens=total_prompt_tokens,
                completion_tokens=total_completion_tokens,
                latency_ms=int((time.monotonic() - t0) * 1000),
            )

        call = turn.tool_calls[0]
        try:
            parsed_args = json.loads(call.raw_arguments) if call.raw_arguments.strip() else {}
        except json.JSONDecodeError:
            return EpisodeResult(
                chosen_tool=call.name or None,
                tool_matched=call.name == expected_tool,
                schema_valid=False,
                correct=False,
                failure_mode="malformed_json",
                steps=step,
                used_search=bool(search_queries),
                self_corrected=had_recoverable_error,
                search_queries=tuple(search_queries),
                prompt_tokens=total_prompt_tokens,
                completion_tokens=total_completion_tokens,
                latency_ms=int((time.monotonic() - t0) * 1000),
            )

        if not isinstance(parsed_args, dict):
            return EpisodeResult(
                chosen_tool=call.name or None,
                tool_matched=call.name == expected_tool,
                schema_valid=False,
                correct=False,
                failure_mode="malformed_json",
                steps=step,
                used_search=bool(search_queries),
                self_corrected=had_recoverable_error,
                search_queries=tuple(search_queries),
                prompt_tokens=total_prompt_tokens,
                completion_tokens=total_completion_tokens,
                latency_ms=int((time.monotonic() - t0) * 1000),
            )

        if call.name == TOOL_SEARCH_NAME and mode == "tiered":
            query_val = str(parsed_args.get("query") or "").strip()
            if query_val:
                search_queries.append(query_val)
            try:
                search_result = asyncio.run(execute_tool_search(parsed_args, catalog))
                for entry in search_result["tools"]:
                    found_name = str(entry["name"])
                    if found_name in by_name and found_name not in active_by_name:
                        active_by_name[found_name] = by_name[found_name]
                payload_out: dict[str, Any] = search_result
            except ValueError as exc:
                payload_out = {"isError": True, "error": str(exc)}
            _append_tool_exchange(
                messages, content=turn.content, call=call, tool_output=payload_out
            )
            continue

        target_spec = by_name.get(call.name)
        if target_spec is None:
            if step < max_steps:
                had_recoverable_error = True
                hint = (
                    f" Call `{TOOL_SEARCH_NAME}` to discover exact upstream tool names and schemas."
                    if mode == "tiered"
                    else " Choose an exact tool name from the provided tools list."
                )
                _append_tool_exchange(
                    messages,
                    content=turn.content,
                    call=call,
                    tool_output={
                        "isError": True,
                        "error": f"Unknown tool {call.name!r}.{hint}",
                    },
                )
                continue
            return EpisodeResult(
                chosen_tool=call.name,
                tool_matched=False,
                schema_valid=False,
                correct=False,
                failure_mode="unknown_tool",
                steps=step,
                used_search=bool(search_queries),
                self_corrected=had_recoverable_error,
                search_queries=tuple(search_queries),
                prompt_tokens=total_prompt_tokens,
                completion_tokens=total_completion_tokens,
                latency_ms=int((time.monotonic() - t0) * 1000),
            )

        errors = json_schema.validate(target_spec.get("inputSchema") or {}, parsed_args)
        if errors and step < max_steps:
            had_recoverable_error = True
            if call.name not in active_by_name:
                active_by_name[call.name] = target_spec
            _append_tool_exchange(
                messages,
                content=turn.content,
                call=call,
                tool_output={
                    "isError": True,
                    "error": "Invalid tool arguments",
                    "violations": [e.as_dict() for e in errors],
                    "expectedSchema": target_spec.get("inputSchema") or {},
                },
            )
            continue

        latency_ms = int((time.monotonic() - t0) * 1000)
        matched = call.name == expected_tool
        valid_args = len(errors) == 0
        if not matched:
            failure: str | None = "wrong_tool"
        elif not valid_args:
            failure = "schema_invalid"
        else:
            failure = None

        return EpisodeResult(
            chosen_tool=call.name,
            tool_matched=matched,
            schema_valid=valid_args,
            correct=matched and valid_args,
            failure_mode=failure,
            steps=step,
            used_search=bool(search_queries),
            self_corrected=had_recoverable_error,
            search_queries=tuple(search_queries),
            prompt_tokens=total_prompt_tokens,
            completion_tokens=total_completion_tokens,
            latency_ms=latency_ms,
            schema_errors=tuple(f"{e.path or '/'}: {e.message}" for e in errors),
        )

    return EpisodeResult(
        chosen_tool=None,
        tool_matched=False,
        schema_valid=False,
        correct=False,
        failure_mode="max_steps_exceeded",
        steps=max_steps,
        used_search=bool(search_queries),
        self_corrected=had_recoverable_error,
        search_queries=tuple(search_queries),
        prompt_tokens=total_prompt_tokens,
        completion_tokens=total_completion_tokens,
        latency_ms=int((time.monotonic() - t0) * 1000),
    )


__all__ = [
    "ChatClient",
    "ChatTurnResponse",
    "EpisodeResult",
    "OllamaChatClient",
    "OpenAICompatibleChatClient",
    "RoutingMode",
    "ToolCallTurn",
    "run_agent_episode",
]
