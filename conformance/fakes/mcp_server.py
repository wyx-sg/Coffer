"""Fake MCP server: shared tool registry/dispatch for stdio and Streamable HTTP.

Stdio mode is runnable directly:
    python3 -m conformance.fakes.mcp_server --transport stdio --config cfg.json --log calls.jsonl

Behavior kinds inside each tool's ``behavior``:
- ``ok``: return ``result``
- ``delay``: sleep ``delay_ms`` then return ``result``
- ``rpc_error``: answer a JSON-RPC error with ``code`` / ``message``
- ``crash``: die mid-frame (stdio) or drop the connection (HTTP), so callers
  must treat the write as ``sent_unknown`` and never replay it.
- ``env_check``: compare an injected environment variable against ``expected``.
"""

from __future__ import annotations

import argparse
import fcntl
import json
import os
import sys
import time
from pathlib import Path
from typing import Any, Callable

from .server_base import (
    DropConnection,
    LocalHttpServer,
    RecordedRequest,
    StreamResponse,
    json_response,
)

_SENSITIVE_MARKERS = ("SECRET", "TOKEN", "KEY", "PASS", "AUTH", "COOKIE", "CREDENTIAL")
PROTOCOL_VERSION = "2024-11-05"


def redacted_env() -> dict[str, str]:
    result: dict[str, str] = {}
    for key, value in os.environ.items():
        upper = key.upper()
        if any(marker in upper for marker in _SENSITIVE_MARKERS):
            result[key] = "[REDACTED]"
        else:
            result[key] = value
    return result


class McpCore:
    def __init__(
        self,
        tools_provider: Callable[[], list[dict[str, Any]]],
        *,
        log_path: str | Path | None = None,
        server_name: str = "fake-mcp",
        prompts_provider: Callable[[], list[dict[str, Any]]] | None = None,
        resources_provider: Callable[[], list[dict[str, Any]]] | None = None,
    ) -> None:
        self._tools_provider = tools_provider
        self._prompts_provider = prompts_provider or (lambda: [])
        self._resources_provider = resources_provider or (lambda: [])
        self._log_path = Path(log_path) if log_path else None
        self._server_name = server_name

    def load_tools(self) -> list[dict[str, Any]]:
        return [tool for tool in self._tools_provider() if isinstance(tool, dict)]

    def load_prompts(self) -> list[dict[str, Any]]:
        return [item for item in self._prompts_provider() if isinstance(item, dict)]

    def load_resources(self) -> list[dict[str, Any]]:
        return [item for item in self._resources_provider() if isinstance(item, dict)]

    def find_tool(self, name: str) -> dict[str, Any] | None:
        for tool in self.load_tools():
            if tool.get("name") == name:
                return tool
        return None

    def log_call(
        self, method: str, tool: str | None = None, arguments: Any = None
    ) -> None:
        if self._log_path is None:
            return
        event = {
            "pid": os.getpid(),
            "method": method,
            "tool": tool,
            "arguments": arguments,
            "env_keys": sorted(os.environ.keys()),
            "redacted_env": redacted_env(),
            "ts": time.time(),
        }
        self._log_path.parent.mkdir(parents=True, exist_ok=True)
        with open(self._log_path, "a", encoding="utf-8") as handle:
            fcntl.flock(handle.fileno(), fcntl.LOCK_EX)
            try:
                handle.write(json.dumps(event) + "\n")
                handle.flush()
            finally:
                fcntl.flock(handle.fileno(), fcntl.LOCK_UN)

    def call_tool(self, name: str, arguments: Any) -> dict[str, Any]:
        self.log_call("tools/call", tool=name, arguments=arguments)
        tool = self.find_tool(name)
        if tool is None:
            return {
                "kind": "rpc_error",
                "code": -32602,
                "message": f"unknown tool: {name}",
            }
        behavior = tool.get("behavior") or {"kind": "ok", "result": {"ok": True}}
        kind = str(behavior.get("kind") or "ok")
        if kind == "ok":
            return {"kind": "result", "result": behavior.get("result", {"ok": True})}
        if kind == "delay":
            time.sleep(max(int(behavior.get("delay_ms", 0)), 0) / 1000.0)
            return {"kind": "result", "result": behavior.get("result", {"ok": True})}
        if kind == "rpc_error":
            return {
                "kind": "rpc_error",
                "code": int(behavior.get("code", -32000)),
                "message": str(behavior.get("message", "upstream failure")),
            }
        if kind == "crash":
            return {"kind": "crash"}
        if kind == "env_check":
            env_key = str(behavior.get("env_key", ""))
            value = os.environ.get(env_key)
            expected = behavior.get("expected")
            matches = (value == expected) if expected is not None else (value is not None)
            return {
                "kind": "result",
                "result": {"matches": matches, "env_key": env_key, "present": value is not None},
            }
        return {"kind": "result", "result": behavior.get("result", {"ok": True})}

    def handle_message(self, message: dict[str, Any]) -> dict[str, Any] | str | None:
        """Return a JSON-RPC response dict, the sentinel ``"crash"``, or None
        for notifications."""
        method = str(message.get("method") or "")
        msg_id = message.get("id")
        params = message.get("params") if isinstance(message.get("params"), dict) else {}
        if method == "notifications/initialized":
            return None
        if method == "initialize":
            self.log_call("initialize")
            return {
                "jsonrpc": "2.0",
                "id": msg_id,
                "result": {
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {
                        "tools": {"listChanged": True},
                        "prompts": {"listChanged": False},
                        "resources": {"subscribe": False, "listChanged": False},
                    },
                    "serverInfo": {"name": self._server_name, "version": "0.1.0"},
                },
            }
        if method == "tools/list":
            self.log_call("tools/list")
            tools = []
            for tool in self.load_tools():
                entry: dict[str, Any] = {
                    "name": tool.get("name", ""),
                    "description": tool.get("description", ""),
                    "inputSchema": tool.get("inputSchema", {"type": "object"}),
                }
                if "annotations" in tool:
                    entry["annotations"] = tool["annotations"]
                tools.append(entry)
            return {"jsonrpc": "2.0", "id": msg_id, "result": {"tools": tools}}
        if method == "tools/call":
            name = str(params.get("name") or "")
            arguments = params.get("arguments")
            outcome = self.call_tool(name, arguments)
            if outcome["kind"] == "crash":
                return "crash"
            if outcome["kind"] == "rpc_error":
                return {
                    "jsonrpc": "2.0",
                    "id": msg_id,
                    "error": {"code": outcome["code"], "message": outcome["message"]},
                }
            result = outcome["result"]
            return {
                "jsonrpc": "2.0",
                "id": msg_id,
                "result": {
                    "content": [
                        {
                            "type": "text",
                            "text": json.dumps(result, ensure_ascii=False),
                        }
                    ],
                    "isError": False,
                },
            }
        if method == "prompts/list":
            self.log_call("prompts/list")
            prompts = [
                {
                    "name": item.get("name", ""),
                    "description": item.get("description", ""),
                    "arguments": item.get("arguments", []),
                }
                for item in self.load_prompts()
            ]
            return {"jsonrpc": "2.0", "id": msg_id, "result": {"prompts": prompts}}
        if method == "prompts/get":
            name = str(params.get("name") or "")
            arguments = params.get("arguments") or {}
            self.log_call("prompts/get", tool=name, arguments=arguments)
            prompt = next((item for item in self.load_prompts() if item.get("name") == name), None)
            if prompt is None:
                return {
                    "jsonrpc": "2.0",
                    "id": msg_id,
                    "error": {"code": -32602, "message": f"unknown prompt: {name}"},
                }
            messages = prompt.get("messages") or [
                {
                    "role": "user",
                    "content": {"type": "text", "text": f"{name}: {json.dumps(arguments, sort_keys=True)}"},
                }
            ]
            return {
                "jsonrpc": "2.0",
                "id": msg_id,
                "result": {"description": prompt.get("description", ""), "messages": messages},
            }
        if method == "resources/list":
            self.log_call("resources/list")
            resources = [
                {
                    "uri": item.get("uri", ""),
                    "name": item.get("name", ""),
                    "description": item.get("description", ""),
                    "mimeType": item.get("mimeType", "text/plain"),
                }
                for item in self.load_resources()
                if item.get("template") is not True
            ]
            templates = [
                {
                    "uriTemplate": item.get("uriTemplate", item.get("uri", "")),
                    "name": item.get("name", ""),
                    "description": item.get("description", ""),
                    "mimeType": item.get("mimeType", "text/plain"),
                }
                for item in self.load_resources()
                if item.get("template") is True
            ]
            return {
                "jsonrpc": "2.0",
                "id": msg_id,
                "result": {"resources": resources, "resourceTemplates": templates},
            }
        if method == "resources/read":
            uri = str(params.get("uri") or "")
            self.log_call("resources/read", tool=uri)
            resource = next((item for item in self.load_resources() if item.get("uri") == uri), None)
            if resource is None:
                return {
                    "jsonrpc": "2.0",
                    "id": msg_id,
                    "error": {"code": -32002, "message": f"resource not found: {uri}"},
                }
            return {
                "jsonrpc": "2.0",
                "id": msg_id,
                "result": {
                    "contents": [
                        {
                            "uri": uri,
                            "mimeType": resource.get("mimeType", "text/plain"),
                            "text": resource.get("text", ""),
                        }
                    ]
                },
            }
        if msg_id is None:
            return None
        return {
            "jsonrpc": "2.0",
            "id": msg_id,
            "error": {"code": -32601, "message": f"method not found: {method}"},
        }


def _read_config_tools(config_path: str | None) -> list[dict[str, Any]]:
    if not config_path:
        return []
    path = Path(config_path)
    if not path.exists():
        return []
    try:
        data = json.loads(path.read_text())
    except (OSError, json.JSONDecodeError):
        return []
    if isinstance(data, dict):
        tools = data.get("tools")
        return tools if isinstance(tools, list) else []
    return data if isinstance(data, list) else []


def _read_config_list(config_path: str | None, key: str) -> list[dict[str, Any]]:
    if not config_path:
        return []
    path = Path(config_path)
    if not path.exists():
        return []
    try:
        data = json.loads(path.read_text())
    except (OSError, json.JSONDecodeError):
        return []
    if isinstance(data, dict):
        items = data.get(key)
        return items if isinstance(items, list) else []
    return []


def run_stdio(config_path: str | None, log_path: str | None) -> int:
    core = McpCore(
        lambda: _read_config_tools(config_path),
        log_path=log_path,
        prompts_provider=lambda: _read_config_list(config_path, "prompts"),
        resources_provider=lambda: _read_config_list(config_path, "resources"),
    )
    for raw_line in sys.stdin:
        line = raw_line.strip()
        if not line:
            continue
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            error = {
                "jsonrpc": "2.0",
                "id": None,
                "error": {"code": -32700, "message": "parse error"},
            }
            sys.stdout.write(json.dumps(error) + "\n")
            sys.stdout.flush()
            continue
        if not isinstance(message, dict):
            continue
        try:
            response = core.handle_message(message)
        except Exception as exc:  # noqa: BLE001 - fake diagnostics
            response = {
                "jsonrpc": "2.0",
                "id": message.get("id"),
                "error": {"code": -32000, "message": f"fake server error: {exc!r}"},
            }
        if response == "crash":
            sys.stdout.write('{"jsonrpc":')
            sys.stdout.flush()
            os._exit(1)
        if response is None:
            continue
        sys.stdout.write(json.dumps(response) + "\n")
        sys.stdout.flush()
    return 0


class FakeHttpMcpServer(LocalHttpServer):
    def __init__(
        self,
        config: dict[str, Any] | list[dict[str, Any]] | None = None,
        *,
        expected_auth: str | None = None,
        auth_header: str = "Authorization",
        sse: bool = False,
        require_session_id: bool = True,
        log_path: str | Path | None = None,
    ) -> None:
        prompts: list[dict[str, Any]] = []
        resources: list[dict[str, Any]] = []
        if isinstance(config, dict):
            tools = config.get("tools") or []
            prompts = config.get("prompts") or []
            resources = config.get("resources") or []
        elif isinstance(config, list):
            tools = config
        else:
            tools = []
        self.tools = list(tools)
        self.prompts = list(prompts)
        self.resources = list(resources)
        self.expected_auth = expected_auth
        self.auth_header = auth_header.lower()
        self.sse = sse
        self.require_session_id = require_session_id
        self.session_id: str | None = None
        self._core = McpCore(
            lambda: self.tools,
            log_path=log_path,
            server_name="fake-mcp-http",
            prompts_provider=lambda: self.prompts,
            resources_provider=lambda: self.resources,
        )
        super().__init__()

    def dispatch(self, request: RecordedRequest) -> Any:
        if request.method != "POST" or request.path != "/mcp":
            return json_response({"error": "not found"}, status=404)
        if self.expected_auth is not None:
            if request.headers.get(self.auth_header) != self.expected_auth:
                return json_response({"error": "unauthorized"}, status=401)
        message = request.body_json
        if not isinstance(message, dict):
            return json_response(
                {
                    "jsonrpc": "2.0",
                    "id": None,
                    "error": {"code": -32700, "message": "parse error"},
                },
                status=400,
            )
        method = str(message.get("method") or "")
        is_initialize = method == "initialize"
        session_header = request.header("mcp-session-id")
        if self.require_session_id and not is_initialize:
            if not session_header or (
                self.session_id is not None and session_header != self.session_id
            ):
                return json_response(
                    {
                        "jsonrpc": "2.0",
                        "id": message.get("id"),
                        "error": {"code": -32001, "message": "missing or invalid Mcp-Session-Id"},
                    },
                    status=400,
                )
        if is_initialize and self.session_id is None:
            self.session_id = f"sess-{self._counter_id()}"
        response = self._core.handle_message(message)
        if response == "crash":
            raise DropConnection("dropping mcp http connection")
        if response is None:
            return (202, {}, b"")
        extra_headers: dict[str, str] = {}
        if self.session_id is not None:
            extra_headers["Mcp-Session-Id"] = self.session_id
        if self.sse:
            frame = f"event: message\ndata: {json.dumps(response, ensure_ascii=False)}\n\n"
            headers = {
                "Content-Type": "text/event-stream",
                "Cache-Control": "no-cache",
                "Mcp-Session-Id": self.session_id or "",
            }
            return StreamResponse(headers=headers, chunks=[frame])
        return json_response(response, headers=extra_headers)

    def _counter_id(self) -> str:
        self._id_counter = getattr(self, "_id_counter", 0) + 1
        return str(self._id_counter)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Fake MCP server (stdio transport)")
    parser.add_argument("--transport", choices=("stdio",), default="stdio")
    parser.add_argument("--config", default=None)
    parser.add_argument("--log", default=None)
    args = parser.parse_args(argv)
    return run_stdio(args.config, args.log)


if __name__ == "__main__":
    raise SystemExit(main())
