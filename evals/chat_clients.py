"""Stdlib HTTP chat-completion clients for multi-turn tool-routing evals.

Supports two wire paths without external SDK dependencies:

* :class:`OllamaChatClient` — calls Ollama's ``/api/generate`` in ``raw`` mode
  using the Hermes/Qwen ``<tools>`` / ``<tool_call>`` template with explicit
  ``options.num_ctx`` (32 768 by default). Unlike ``/v1/chat/completions`` (which
  ignores ``num_ctx`` and clips large tool lists to 2048-4096 tokens) and
  ``/api/chat`` (whose Go parser silently drops ``<tool_call>`` blocks naming an
  unlisted tool, hiding direct calls to hidden tools), raw generation preserves
  every emitted ``<tool_call>`` alongside ``prompt_eval_count``.
* :class:`OpenAICompatibleChatClient` — calls ``/v1/chat/completions`` on any
  OpenAI-compatible endpoint (Coffer's local model proxy ``/openai/v1``, OpenAI,
  OpenRouter, vLLM, LM Studio).
"""

from __future__ import annotations

import json
import re
import urllib.request
from dataclasses import dataclass
from typing import Any, Protocol

_TOOL_CALL_RE = re.compile(r"<tool_call>\s*(\{.*?\})\s*</tool_call>", re.DOTALL)


@dataclass(frozen=True)
class ToolCallTurn:
    """One function call emitted by the model inside an assistant turn."""

    call_id: str
    name: str
    raw_arguments: str


@dataclass(frozen=True)
class ChatTurnResponse:
    """Normalised response from one chat-completion turn with ``tools``."""

    content: str
    tool_calls: tuple[ToolCallTurn, ...]
    prompt_tokens: int | None = None
    completion_tokens: int | None = None


class ChatClient(Protocol):
    """Port for one non-streaming chat-completion turn with ``tools``."""

    def complete(
        self,
        messages: list[dict[str, Any]],
        tools: list[dict[str, Any]],
        *,
        temperature: float,
    ) -> ChatTurnResponse: ...


def _extract_tool_calls(raw_calls: list[dict[str, Any]]) -> tuple[ToolCallTurn, ...]:
    calls: list[ToolCallTurn] = []
    for idx, tc in enumerate(raw_calls):
        fn = tc.get("function") or {}
        args = fn.get("arguments", "{}")
        if not isinstance(args, str):
            args = json.dumps(args, ensure_ascii=False)
        calls.append(
            ToolCallTurn(
                call_id=str(tc.get("id") or f"call_{idx}"),
                name=str(fn.get("name") or ""),
                raw_arguments=args,
            )
        )
    return tuple(calls)


def parse_raw_tool_calls(text: str) -> tuple[str, tuple[ToolCallTurn, ...]]:
    """Parse ``<tool_call>{...}</tool_call>`` blocks from a raw ChatML completion."""
    calls: list[ToolCallTurn] = []
    for idx, match in enumerate(_TOOL_CALL_RE.finditer(text)):
        blob = match.group(1).strip()
        try:
            obj = json.loads(blob)
        except json.JSONDecodeError:
            calls.append(ToolCallTurn(call_id=f"call_{idx}", name="", raw_arguments=blob))
            continue
        if not isinstance(obj, dict):
            continue
        name = str(obj.get("name") or "")
        args = obj.get("arguments", {})
        raw_args = args if isinstance(args, str) else json.dumps(args, ensure_ascii=False)
        calls.append(ToolCallTurn(call_id=f"call_{idx}", name=name, raw_arguments=raw_args))
    cleaned = _TOOL_CALL_RE.sub("", text).strip()
    return cleaned, tuple(calls)


def _render_chatml_prompt(messages: list[dict[str, Any]], tools: list[dict[str, Any]]) -> str:
    """Render ChatML with Hermes/Qwen ``<tools>`` definitions for ``raw`` generation."""
    sys_parts = [
        str(m["content"]) for m in messages if m.get("role") == "system" and m.get("content")
    ]
    tools_xml = "\n".join(json.dumps(t, ensure_ascii=False) for t in tools)
    header = "\n\n".join(sys_parts)
    if tools:
        tool_block = (
            "# Tools\n\n"
            "You may call one or more functions to assist with the user query.\n\n"
            "You are provided with function signatures within <tools></tools> XML tags:\n"
            f"<tools>\n{tools_xml}\n</tools>\n\n"
            "For each function call, return a json object with function name and arguments "
            "within <tool_call></tool_call> XML tags:\n"
            "<tool_call>\n"
            '{"name": <function-name>, "arguments": <args-json-object>}\n'
            "</tool_call>"
        )
        header = f"{header}\n\n{tool_block}" if header else tool_block

    blocks = [f"<|im_start|>system\n{header}<|im_end|>"]
    for m in messages:
        role = m.get("role")
        if role == "system":
            continue
        if role == "user":
            blocks.append(f"<|im_start|>user\n{m.get('content', '')}<|im_end|>")
        elif role == "assistant":
            tcs = m.get("tool_calls") or []
            parts: list[str] = []
            if m.get("content"):
                parts.append(str(m["content"]))
            for tc in tcs:
                fn = tc.get("function") or {}
                fn_name = fn.get("name", "")
                raw_a = fn.get("arguments", "{}")
                parts.append(
                    f'<tool_call>\n{{"name": "{fn_name}", "arguments": {raw_a}}}\n</tool_call>'
                )
            blocks.append("<|im_start|>assistant\n" + "\n".join(parts) + "<|im_end|>")
        elif role == "tool":
            tool_out = m.get("content", "")
            blocks.append(
                f"<|im_start|>user\n<tool_response>\n{tool_out}\n</tool_response><|im_end|>"
            )
    blocks.append("<|im_start|>assistant\n")
    return "\n".join(blocks)


class OpenAICompatibleChatClient:
    """Stdlib HTTP client for ``/v1/chat/completions`` with ``tools``."""

    def __init__(
        self,
        *,
        base_url: str,
        model: str,
        api_key: str | None = None,
        timeout: float = 90.0,
    ) -> None:
        base = base_url.rstrip("/")
        self._url = (
            f"{base}/chat/completions" if base.endswith("/v1") else f"{base}/v1/chat/completions"
        )
        self._model = model
        self._api_key = api_key
        self._timeout = timeout

    def complete(
        self,
        messages: list[dict[str, Any]],
        tools: list[dict[str, Any]],
        *,
        temperature: float,
    ) -> ChatTurnResponse:
        body: dict[str, Any] = {
            "model": self._model,
            "messages": messages,
            "tools": tools,
            "temperature": temperature,
        }
        headers = {"Content-Type": "application/json"}
        if self._api_key:
            headers["Authorization"] = f"Bearer {self._api_key}"
        req = urllib.request.Request(
            self._url, data=json.dumps(body).encode("utf-8"), headers=headers
        )
        with urllib.request.urlopen(req, timeout=self._timeout) as resp:
            payload = json.loads(resp.read())

        msg = payload["choices"][0]["message"]
        usage = payload.get("usage") or {}
        return ChatTurnResponse(
            content=str(msg.get("content") or ""),
            tool_calls=_extract_tool_calls(msg.get("tool_calls") or []),
            prompt_tokens=usage.get("prompt_tokens"),
            completion_tokens=usage.get("completion_tokens"),
        )


class OllamaChatClient:
    """Stdlib HTTP client for Ollama's ``/api/generate`` (raw ChatML + ``num_ctx``)."""

    def __init__(
        self,
        *,
        base_url: str,
        model: str,
        num_ctx: int = 32768,
        timeout: float = 180.0,
    ) -> None:
        self._url = f"{base_url.rstrip('/')}/api/generate"
        self._model = model
        self._num_ctx = num_ctx
        self._timeout = timeout

    def complete(
        self,
        messages: list[dict[str, Any]],
        tools: list[dict[str, Any]],
        *,
        temperature: float,
    ) -> ChatTurnResponse:
        prompt = _render_chatml_prompt(messages, tools)
        body: dict[str, Any] = {
            "model": self._model,
            "prompt": prompt,
            "raw": True,
            "stream": False,
            "options": {
                "num_ctx": self._num_ctx,
                "temperature": temperature,
                "stop": ["<|im_end|>"],
            },
        }
        req = urllib.request.Request(
            self._url,
            data=json.dumps(body).encode("utf-8"),
            headers={"Content-Type": "application/json"},
        )
        with urllib.request.urlopen(req, timeout=self._timeout) as resp:
            payload = json.loads(resp.read())

        content, calls = parse_raw_tool_calls(str(payload.get("response") or ""))
        return ChatTurnResponse(
            content=content,
            tool_calls=calls,
            prompt_tokens=payload.get("prompt_eval_count"),
            completion_tokens=payload.get("eval_count"),
        )


__all__ = [
    "ChatClient",
    "ChatTurnResponse",
    "OllamaChatClient",
    "OpenAICompatibleChatClient",
    "ToolCallTurn",
    "parse_raw_tool_calls",
]
