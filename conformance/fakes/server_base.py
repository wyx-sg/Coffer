"""Shared loopback HTTP fake infrastructure for conformance tests.

Every fake server binds 127.0.0.1:0, records each request, supports context
manager teardown, and exposes a condition-based ``wait_for`` helper so tests do
not need fragile sleeps.
"""

from __future__ import annotations

import json
import threading
import time
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any, Callable
from urllib.parse import parse_qs, urlsplit


@dataclass
class RecordedRequest:
    method: str
    path: str
    query: dict[str, str]
    headers: dict[str, str]
    body_bytes: bytes
    body_json: Any | None
    timestamp: float

    def header(self, name: str, default: str = "") -> str:
        return self.headers.get(name.lower(), default)


@dataclass
class StreamResponse:
    status: int = 200
    headers: dict[str, str] = field(default_factory=lambda: {"Content-Type": "text/event-stream"})
    chunks: list[bytes | str] = field(default_factory=list)
    initial_delay_s: float = 0.0
    chunk_delay_s: float = 0.0


class DropConnection(Exception):
    """Raised by a fake dispatch to close the socket without sending a response."""


def json_response(
    payload: Any, status: int = 200, headers: dict[str, str] | None = None
) -> tuple[int, dict[str, str], bytes]:
    hdrs = {"Content-Type": "application/json"}
    if headers:
        hdrs.update(headers)
    body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
    return status, hdrs, body


class FakeRequestHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "CofferFake/1.0"

    def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
        del format, args

    def _record(self, method: str) -> RecordedRequest:
        parsed = urlsplit(self.path)
        query = {
            key: values[-1]
            for key, values in parse_qs(parsed.query, keep_blank_values=True).items()
        }
        length = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(length) if length > 0 else b""
        body_json: Any | None = None
        if body:
            try:
                body_json = json.loads(body.decode("utf-8"))
            except (UnicodeDecodeError, json.JSONDecodeError):
                body_json = None
        headers = {key.lower(): value for key, value in self.headers.items()}
        return RecordedRequest(
            method=method,
            path=parsed.path,
            query=query,
            headers=headers,
            body_bytes=body,
            body_json=body_json,
            timestamp=time.time(),
        )

    def _handle(self, method: str) -> None:
        request = self._record(method)
        server: LocalHttpServer = self.server  # type: ignore[assignment]
        server.record(request)
        try:
            response = server.dispatch(request)
        except DropConnection:
            self.close_connection = True
            return
        except Exception as exc:  # noqa: BLE001 - fake diagnostics
            response = json_response({"error": f"fake dispatch error: {exc!r}"}, status=500)
        if isinstance(response, StreamResponse):
            self._send_stream(response)
            return
        status, headers, body = response
        if isinstance(body, str):
            body = body.encode("utf-8")
        self.send_response(status)
        hdrs = {key: value for key, value in headers.items()}
        if not any(key.lower() == "content-type" for key in hdrs):
            hdrs["Content-Type"] = "application/json"
        if not any(key.lower() == "content-length" for key in hdrs):
            hdrs["Content-Length"] = str(len(body))
        for key, value in hdrs.items():
            self.send_header(key, value)
        self.end_headers()
        if method != "HEAD":
            try:
                self.wfile.write(body)
            except (BrokenPipeError, ConnectionResetError):
                pass

    def _send_stream(self, response: StreamResponse) -> None:
        self.close_connection = True
        try:
            self.send_response(response.status)
            for key, value in response.headers.items():
                self.send_header(key, value)
            self.send_header("Connection", "close")
            self.end_headers()
            for index, chunk in enumerate(response.chunks):
                delay = response.initial_delay_s if index == 0 else response.chunk_delay_s
                if delay > 0:
                    time.sleep(delay)
                data = chunk.encode("utf-8") if isinstance(chunk, str) else chunk
                self.wfile.write(data)
                self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_GET(self) -> None:  # noqa: N802
        self._handle("GET")

    def do_POST(self) -> None:  # noqa: N802
        self._handle("POST")

    def do_PUT(self) -> None:  # noqa: N802
        self._handle("PUT")

    def do_PATCH(self) -> None:  # noqa: N802
        self._handle("PATCH")

    def do_DELETE(self) -> None:  # noqa: N802
        self._handle("DELETE")

    def do_HEAD(self) -> None:  # noqa: N802
        self._handle("HEAD")


class LocalHttpServer(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True

    def __init__(self, handler_cls: type[BaseHTTPRequestHandler] = FakeRequestHandler) -> None:
        self._state_cond = threading.Condition()
        self.requests: list[RecordedRequest] = []
        self._thread: threading.Thread | None = None
        super().__init__(("127.0.0.1", 0), handler_cls)

    @property
    def port(self) -> int:
        return int(self.server_address[1])

    @property
    def base_url(self) -> str:
        return f"http://127.0.0.1:{self.port}"

    @property
    def state_cond(self) -> threading.Condition:
        return self._state_cond

    def start(self) -> LocalHttpServer:
        if self._thread is None:
            self._thread = threading.Thread(
                target=self.serve_forever,
                kwargs={"poll_interval": 0.05},
                name=f"fake-{self.port}",
                daemon=True,
            )
            self._thread.start()
        return self

    def __enter__(self) -> LocalHttpServer:
        return self.start()

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> bool:
        del exc_type, exc, tb
        self.close()
        return False

    def close(self) -> None:
        if self._thread is not None:
            try:
                self.shutdown()
            except Exception:  # noqa: BLE001 - best-effort teardown
                pass
            self._thread.join(timeout=2.0)
            self._thread = None
        try:
            self.server_close()
        except Exception:  # noqa: BLE001 - best-effort teardown
            pass

    def record(self, request: RecordedRequest) -> None:
        with self._state_cond:
            self.requests.append(request)
            self._state_cond.notify_all()

    def notify_state(self) -> None:
        with self._state_cond:
            self._state_cond.notify_all()

    def wait_for(
        self,
        predicate: Callable[[RecordedRequest], bool],
        timeout: float = 5.0,
    ) -> RecordedRequest:
        deadline = time.monotonic() + timeout
        with self._state_cond:
            while True:
                for request in self.requests:
                    if predicate(request):
                        return request
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError(
                        f"no matching request within {timeout}s; "
                        f"seen={[(r.method, r.path) for r in self.requests]!r}"
                    )
                self._state_cond.wait(timeout=remaining)

    def dispatch(self, request: RecordedRequest) -> Any:
        return json_response({"error": "not found", "path": request.path}, status=404)

    def wait_for_state(
        self,
        predicate: Callable[[], Any],
        timeout: float = 5.0,
        *,
        description: str = "state",
    ) -> Any:
        """Poll ``predicate`` under the state condition until it returns truthy."""
        deadline = time.monotonic() + timeout
        with self._state_cond:
            while True:
                value = predicate()
                if value:
                    return value
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError(f"timed out waiting for {description} after {timeout}s")
                self._state_cond.wait(timeout=remaining)

