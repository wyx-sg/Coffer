"""Fake model upstream: Anthropic Messages SSE + OpenAI Chat Completions SSE,
model listing probes (``/v1/models``, ``/v1beta/models``) and audio transcription.
"""

from __future__ import annotations

import json
import threading
import time
from collections import deque
from email.parser import BytesParser
from email.policy import default as email_policy
from typing import Any

from .server_base import LocalHttpServer, RecordedRequest, StreamResponse, json_response

_DEFAULT_TEXT = "Hello from fake model."


class FakeModelProvider(LocalHttpServer):
    def __init__(
        self,
        *,
        anthropic_key: str | None = "test-anthropic-key",
        openai_key: str | None = "test-openai-key",
        gemini_key: str | None = "test-gemini-key",
    ) -> None:
        self.anthropic_key = anthropic_key
        self.openai_key = openai_key
        self.gemini_key = gemini_key
        self._scripts: deque[dict[str, Any]] = deque()
        self._lock = threading.Lock()
        self.health_status = {"anthropic": 200, "openai": 200, "gemini": 200}
        self.transcription_text = "fake transcript"
        self.transcription_status = 200
        self._counter = 0
        super().__init__()

    # -- controllable script --------------------------------------------------

    def enqueue_response(
        self,
        *,
        model: str = "",
        text: str = _DEFAULT_TEXT,
        chunks: list[str] | None = None,
        input_tokens: int = 20,
        output_tokens: int = 10,
        cache_read_tokens: int = 0,
        cache_write_tokens: int = 0,
        ttft_ms: int = 0,
        chunk_delay_ms: int = 0,
        status: int = 200,
    ) -> None:
        with self._lock:
            self._scripts.append(
                {
                    "model": model,
                    "text": text,
                    "chunks": chunks,
                    "input_tokens": input_tokens,
                    "output_tokens": output_tokens,
                    "cache_read_tokens": cache_read_tokens,
                    "cache_write_tokens": cache_write_tokens,
                    "ttft_ms": ttft_ms,
                    "chunk_delay_ms": chunk_delay_ms,
                    "status": status,
                }
            )
        self.notify_state()

    def set_transcription_result(self, *, text: str = "fake transcript", status: int = 200) -> None:
        self.transcription_text = text
        self.transcription_status = status

    def set_health_status(self, status: int, *, provider: str = "all") -> None:
        if provider == "all":
            for key in self.health_status:
                self.health_status[key] = status
        else:
            self.health_status[provider] = status

    def set_models_status(self, status: int) -> None:
        """Backwards-friendly alias for injecting a probe health failure."""
        self.set_health_status(status)

    def _next_script(self, model: str) -> dict[str, Any]:
        with self._lock:
            if self._scripts:
                script = self._scripts.popleft()
            else:
                script = {}
        return {
            "model": script.get("model") or model,
            "text": script.get("text", _DEFAULT_TEXT),
            "chunks": script.get("chunks") or [script.get("text", _DEFAULT_TEXT)],
            "input_tokens": script.get("input_tokens", 20),
            "output_tokens": script.get("output_tokens", 10),
            "cache_read_tokens": script.get("cache_read_tokens", 0),
            "cache_write_tokens": script.get("cache_write_tokens", 0),
            "ttft_ms": script.get("ttft_ms", 0),
            "chunk_delay_ms": script.get("chunk_delay_ms", 0),
            "status": script.get("status", 200),
        }

    def _next_id(self, prefix: str) -> str:
        self._counter += 1
        return f"{prefix}-{self._counter}"

    # -- auth helpers ---------------------------------------------------------

    def _anthropic_ok(self, request: RecordedRequest) -> bool:
        if self.anthropic_key is None:
            return True
        return request.header("x-api-key") == self.anthropic_key

    def _openai_ok(self, request: RecordedRequest) -> bool:
        if self.openai_key is None:
            return True
        return request.header("authorization") == f"Bearer {self.openai_key}"

    def _gemini_ok(self, request: RecordedRequest) -> bool:
        if self.gemini_key is None:
            return True
        key = request.header("x-goog-api-key") or request.query.get("key", "")
        return key == self.gemini_key

    # -- dispatch -------------------------------------------------------------

    def dispatch(self, request: RecordedRequest) -> Any:
        method, path = request.method, request.path
        if method == "POST" and path == "/v1/messages":
            return self._anthropic_messages(request)
        if method == "POST" and path == "/v1/chat/completions":
            return self._openai_chat(request)
        if method == "GET" and path == "/v1/models":
            return self._models_list(request)
        if method == "GET" and path == "/v1beta/models":
            return self._gemini_models(request)
        if method == "POST" and path == "/v1/audio/transcriptions":
            return self._transcriptions(request)
        return json_response({"error": {"message": "not found", "path": path}}, status=404)

    def _anthropic_messages(self, request: RecordedRequest) -> Any:
        if not self._anthropic_ok(request):
            return json_response(
                {
                    "type": "error",
                    "error": {"type": "authentication_error", "message": "invalid x-api-key"},
                },
                status=401,
            )
        body = request.body_json if isinstance(request.body_json, dict) else {}
        script = self._next_script(str(body.get("model") or ""))
        if script["status"] != 200:
            return json_response(
                {
                    "type": "error",
                    "error": {"type": "api_error", "message": "simulated upstream failure"},
                },
                status=int(script["status"]),
            )
        model = script["model"]
        usage = {
            "input_tokens": script["input_tokens"],
            "output_tokens": script["output_tokens"],
            "cache_read_input_tokens": script["cache_read_tokens"],
            "cache_creation_input_tokens": script["cache_write_tokens"],
        }
        if not body.get("stream"):
            return json_response(
                {
                    "id": self._next_id("msg"),
                    "type": "message",
                    "role": "assistant",
                    "model": model,
                    "content": [{"type": "text", "text": script["text"]}],
                    "stop_reason": "end_turn",
                    "stop_sequence": None,
                    "usage": usage,
                }
            )
        frames: list[str] = []
        frames.append(
            _sse(
                "message_start",
                {
                    "type": "message_start",
                    "message": {
                        "id": self._next_id("msg"),
                        "type": "message",
                        "role": "assistant",
                        "model": model,
                        "content": [],
                        "stop_reason": None,
                        "stop_sequence": None,
                        "usage": {
                            "input_tokens": script["input_tokens"],
                            "output_tokens": 0,
                            "cache_read_input_tokens": script["cache_read_tokens"],
                            "cache_creation_input_tokens": script["cache_write_tokens"],
                        },
                    },
                },
            )
        )
        frames.append(
            _sse(
                "content_block_start",
                {
                    "type": "content_block_start",
                    "index": 0,
                    "content_block": {"type": "text", "text": ""},
                },
            )
        )
        for chunk in script["chunks"]:
            frames.append(
                _sse(
                    "content_block_delta",
                    {
                        "type": "content_block_delta",
                        "index": 0,
                        "delta": {"type": "text_delta", "text": chunk},
                    },
                )
            )
        frames.append(
            _sse(
                "content_block_stop",
                {"type": "content_block_stop", "index": 0},
            )
        )
        frames.append(
            _sse(
                "message_delta",
                {
                    "type": "message_delta",
                    "delta": {"stop_reason": "end_turn", "stop_sequence": None},
                    "usage": {"output_tokens": script["output_tokens"]},
                },
            )
        )
        frames.append(_sse("message_stop", {"type": "message_stop"}))
        return StreamResponse(
            headers={"Content-Type": "text/event-stream", "Cache-Control": "no-cache"},
            chunks=frames,
            initial_delay_s=script["ttft_ms"] / 1000.0,
            chunk_delay_s=script["chunk_delay_ms"] / 1000.0,
        )

    def _openai_chat(self, request: RecordedRequest) -> Any:
        if not self._openai_ok(request):
            return json_response(
                {
                    "error": {
                        "message": "Incorrect API key provided",
                        "type": "invalid_request_error",
                    }
                },
                status=401,
            )
        body = request.body_json if isinstance(request.body_json, dict) else {}
        script = self._next_script(str(body.get("model") or ""))
        if script["status"] != 200:
            return json_response(
                {"error": {"message": "simulated upstream failure", "type": "api_error"}},
                status=int(script["status"]),
            )
        model = script["model"]
        created = int(time.time())
        completion_id = self._next_id("chatcmpl")
        usage = {
            "prompt_tokens": script["input_tokens"],
            "completion_tokens": script["output_tokens"],
            "total_tokens": script["input_tokens"] + script["output_tokens"],
            "prompt_tokens_details": {"cached_tokens": script["cache_read_tokens"]},
        }
        if not body.get("stream"):
            return json_response(
                {
                    "id": completion_id,
                    "object": "chat.completion",
                    "created": created,
                    "model": model,
                    "choices": [
                        {
                            "index": 0,
                            "message": {"role": "assistant", "content": script["text"]},
                            "finish_reason": "stop",
                        }
                    ],
                    "usage": usage,
                }
            )
        frames: list[str] = []
        for chunk in script["chunks"]:
            frames.append(
                "data: "
                + json.dumps(
                    {
                        "id": completion_id,
                        "object": "chat.completion.chunk",
                        "created": created,
                        "model": model,
                        "choices": [
                            {
                                "index": 0,
                                "delta": {"content": chunk},
                                "finish_reason": None,
                            }
                        ],
                    }
                )
                + "\n\n"
            )
        frames.append(
            "data: "
            + json.dumps(
                {
                    "id": completion_id,
                    "object": "chat.completion.chunk",
                    "created": created,
                    "model": model,
                    "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
                    "usage": usage,
                }
            )
            + "\n\n"
        )
        frames.append("data: [DONE]\n\n")
        return StreamResponse(
            headers={"Content-Type": "text/event-stream", "Cache-Control": "no-cache"},
            chunks=frames,
            initial_delay_s=script["ttft_ms"] / 1000.0,
            chunk_delay_s=script["chunk_delay_ms"] / 1000.0,
        )

    def _models_list(self, request: RecordedRequest) -> Any:
        anthropic = request.header("x-api-key") == self.anthropic_key and self.anthropic_key is not None
        openai = request.header("authorization") == f"Bearer {self.openai_key}" and self.openai_key is not None
        if not (anthropic or openai):
            return json_response(
                {"error": {"message": "unauthorized", "type": "authentication_error"}},
                status=401,
            )
        provider = "anthropic" if anthropic else "openai"
        health = int(self.health_status.get(provider, 200))
        if health != 200:
            return json_response(
                {"error": {"message": "provider unavailable", "type": "api_error"}},
                status=health,
            )
        return json_response(
            {
                "object": "list",
                "data": [
                    {"id": "claude-sonnet-4", "object": "model", "type": "model"},
                    {"id": "gpt-4o", "object": "model", "type": "model"},
                ],
            }
        )

    def _gemini_models(self, request: RecordedRequest) -> Any:
        if not self._gemini_ok(request):
            return json_response(
                {"error": {"code": 401, "message": "API key not valid"}},
                status=401,
            )
        health = int(self.health_status.get("gemini", 200))
        if health != 200:
            return json_response(
                {"error": {"code": health, "message": "provider unavailable"}},
                status=health,
            )
        return json_response(
            {
                "models": [
                    {
                        "name": "models/gemini-2.0-flash",
                        "displayName": "Gemini 2.0 Flash",
                        "supportedGenerationMethods": ["generateContent", "streamGenerateContent"],
                    }
                ]
            }
        )

    def _transcriptions(self, request: RecordedRequest) -> Any:
        if not self._openai_ok(request):
            return json_response(
                {"error": {"message": "Incorrect API key provided", "type": "invalid_request_error"}},
                status=401,
            )
        fields = _parse_multipart(request.header("content-type"), request.body_bytes)
        del fields  # parsed to validate shape; the fake answers from configuration
        status = int(self.transcription_status)
        if status != 200:
            return json_response(
                {"error": {"message": "transcription failed", "type": "api_error"}},
                status=status,
            )
        return json_response({"text": self.transcription_text})


def _sse(event: str, payload: dict[str, Any]) -> str:
    return f"event: {event}\ndata: {json.dumps(payload, ensure_ascii=False)}\n\n"


def _parse_multipart(content_type: str, body: bytes) -> dict[str, Any]:
    if "multipart/form-data" not in content_type.lower():
        return {}
    raw = f"Content-Type: {content_type}\r\nMIME-Version: 1.0\r\n\r\n".encode("utf-8") + body
    message = BytesParser(policy=email_policy).parsebytes(raw)
    parsed: dict[str, Any] = {}
    if not message.is_multipart():
        return parsed
    for part in message.iter_parts():
        name = part.get_param("name", header="content-disposition")
        if not name:
            continue
        payload = part.get_payload(decode=True) or b""
        filename = part.get_filename()
        if filename:
            parsed[name] = {"filename": filename, "data": payload}
        else:
            parsed[name] = payload.decode("utf-8", errors="replace")
    return parsed
