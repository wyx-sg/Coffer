"""Fake custom HTTP tool upstream: auth checks, call counting, 500/timeout/drop."""

from __future__ import annotations

import time
from typing import Any, Callable

from .server_base import (
    DropConnection,
    LocalHttpServer,
    RecordedRequest,
    StreamResponse,
    json_response,
)

RouteHandler = Callable[[RecordedRequest], tuple[int, dict[str, str], Any] | StreamResponse]


class FakeHttpToolServer(LocalHttpServer):
    def __init__(
        self,
        *,
        expected_token: str | None = None,
        header_name: str = "Authorization",
        scheme: str = "Bearer",
    ) -> None:
        self.expected_token = expected_token
        self.header_name = header_name.lower()
        self.scheme = scheme
        self._custom_routes: dict[tuple[str, str], RouteHandler] = {}
        super().__init__()

    # -- auth / routes --------------------------------------------------------

    def _auth_ok(self, request: RecordedRequest) -> bool:
        if self.expected_token is None:
            return True
        auth = request.headers.get(self.header_name)
        if auth is not None:
            expected = f"{self.scheme} {self.expected_token}" if self.scheme else self.expected_token
            return auth == expected or auth == self.expected_token
        api_key = request.headers.get("x-api-key")
        if api_key is not None:
            return api_key == self.expected_token
        return False

    def add_route(self, method: str, path: str, handler: RouteHandler) -> None:
        self._custom_routes[(method.upper(), path)] = handler

    @property
    def request_count(self) -> int:
        with self._state_cond:
            return len(self.requests)

    def count(self, method: str | None = None, path: str | None = None) -> int:
        with self._state_cond:
            total = 0
            for request in self.requests:
                if method is not None and request.method != method.upper():
                    continue
                if path is not None and request.path != path:
                    continue
                total += 1
            return total

    def dispatch(self, request: RecordedRequest) -> Any:
        custom = self._custom_routes.get((request.method, request.path))
        if custom is not None:
            return custom(request)
        if not self._auth_ok(request):
            return json_response({"error": "unauthorized"}, status=401)

        method, path = request.method, request.path
        if method == "GET" and path == "/echo":
            return json_response({"echo": "ok", "auth_ok": True})
        if method == "GET" and path.startswith("/items/"):
            item_id = path.removeprefix("/items/")
            return json_response({"id": item_id, "auth_ok": True, "method": "GET"})
        if method == "POST" and path == "/items":
            return json_response(
                {"created": True, "item": request.body_json, "auth_ok": True}, status=201
            )
        if method == "DELETE" and path.startswith("/items/"):
            item_id = path.removeprefix("/items/")
            return json_response({"deleted": item_id, "auth_ok": True})
        if method == "POST" and path == "/fail/500":
            return json_response({"error": "internal"}, status=500)
        if method in ("POST", "GET") and path == "/fail/timeout":
            try:
                delay_ms = int(request.query.get("delay_ms") or "3000")
            except ValueError:
                delay_ms = 3000
            time.sleep(max(delay_ms, 0) / 1000.0)
            return json_response({"ok": True, "delayed_ms": delay_ms})
        if method == "POST" and path == "/drop":
            raise DropConnection("dropping connection")
        return json_response({"error": "not found", "path": path}, status=404)
