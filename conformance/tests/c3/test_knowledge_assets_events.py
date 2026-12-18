"""C3 P2: restricted knowledge image asset endpoint (G10) and knowledge.changed SSE (G11)."""

from __future__ import annotations

import json
import os
import socket
import time
from pathlib import Path

import httpx

from capabilities import requires


def _write(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


def _http(sock: Path):
    return httpx.Client(transport=httpx.HTTPTransport(uds=str(sock)), base_url="http://localhost", timeout=15.0)


@requires("kb.lint")
def test_knowledge_asset_route_is_restricted(driver, isolated_home: Path) -> None:
    vault = driver.vault()
    knowledge = vault / "knowledge"
    sock = vault.parent / "run" / "daemon.sock"
    _write(knowledge / "acct" / "README.md", b"# Acct\n")
    png = b"\x89PNG\r\n\x1a\nknowledge-image"
    _write(knowledge / "acct" / "assets" / "pic.png", png)
    _write(knowledge / "acct" / "assets" / "note.md", b"# not an image\n")
    executable = knowledge / "acct" / "assets" / "run.png"
    _write(executable, png)
    os.chmod(executable, 0o755)
    big = knowledge / "acct" / "assets" / "big.png"
    big.write_bytes(b"x" * (10 * 1024 * 1024 + 1))
    outside = isolated_home / "outside.png"
    outside.write_bytes(png)
    escape = knowledge / "acct" / "assets" / "escape.png"
    if escape.exists() or escape.is_symlink():
        escape.unlink()
    escape.symlink_to(outside)

    with _http(sock) as http:
        ok = http.get("/v1/knowledge/asset", params={"path": "acct/assets/pic.png"})
        assert ok.status_code == 200, ok.text
        assert ok.headers["content-type"].startswith("image/png")
        assert ok.headers.get("x-content-type-options") == "nosniff"
        assert ok.content == png

        for bad in ("../secrets/token.enc", "/etc/passwd", "acct/../../secrets/token.enc", "acct/\\assets\\pic.png"):
            rejected = http.get("/v1/knowledge/asset", params={"path": bad})
            assert rejected.status_code == 400, rejected.text
            assert rejected.json()["error_code"] == "invalid_knowledge_path"

        md = http.get("/v1/knowledge/asset", params={"path": "acct/assets/note.md"})
        assert md.status_code == 415
        assert md.json()["error_code"] == "knowledge_asset_unsupported_type"

        missing = http.get("/v1/knowledge/asset", params={"path": "acct/assets/missing.png"})
        assert missing.status_code == 404
        assert missing.json()["error_code"] == "knowledge_asset_not_found"

        escaped = http.get("/v1/knowledge/asset", params={"path": "acct/assets/escape.png"})
        assert escaped.status_code == 403
        assert escaped.json()["error_code"] == "knowledge_asset_forbidden"

        executable_resp = http.get("/v1/knowledge/asset", params={"path": "acct/assets/run.png"})
        assert executable_resp.status_code == 403
        assert executable_resp.json()["error_code"] == "knowledge_asset_forbidden"

        oversized = http.get("/v1/knowledge/asset", params={"path": "acct/assets/big.png"})
        assert oversized.status_code == 413
        assert oversized.json()["error_code"] == "knowledge_asset_too_large"


def _read_until(sock: socket.socket, needle: bytes, timeout: float) -> bytes:
    received = b""
    deadline = time.monotonic() + timeout
    while needle not in received and time.monotonic() < deadline:
        sock.settimeout(max(0.1, deadline - time.monotonic()))
        try:
            chunk = sock.recv(4096)
        except socket.timeout:
            break
        if not chunk:
            break
        received += chunk
    return received


@requires("kb.lint")
def test_knowledge_changed_sse_emits_for_external_changes(driver) -> None:
    vault = driver.vault()
    knowledge = vault / "knowledge"
    _write(knowledge / "team" / "README.md", b"# Team\n")
    sock_path = vault.parent / "run" / "daemon.sock"
    # Allow the daemon watcher to capture its baseline snapshot.
    time.sleep(1.2)
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.settimeout(6.0)
    sock.connect(str(sock_path))
    sock.sendall(b"GET /v1/events HTTP/1.1\r\nHost: localhost\r\nAccept: text/event-stream\r\n\r\n")
    try:
        headers = _read_until(sock, b"\r\n\r\n", 3.0)
        assert b"text/event-stream" in headers
        _write(knowledge / "team" / "external.md", b"# External edit\n")
        received = headers + _read_until(sock, b"event: knowledge.changed", 8.0)
        assert b"event: knowledge.changed" in received
        text = received.decode("utf-8", errors="replace")
        marker = "event: knowledge.changed\ndata: "
        assert marker in text
        payload_line = text.split(marker, 1)[1].splitlines()[0]
        payload = json.loads(payload_line)
        assert payload["event"] == "knowledge.changed"
        assert payload["reason"] == "external_change"
        assert payload["added"] >= 1
        assert payload["at"] > 0
        # Debounced: a single external write does not loop into repeated events.
        extra = _read_until(sock, b"event: knowledge.changed", 1.8)
        assert b"event: knowledge.changed" not in extra
    finally:
        sock.close()
