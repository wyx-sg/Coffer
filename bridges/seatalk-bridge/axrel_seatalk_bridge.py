#!/usr/bin/env python3
"""Thin zero-Keychain SeaTalk WebSocket bridge process.

Reads credentials from the first stdin line, imports the operator-supplied
`seatalk_oapi_sdk` from `sdk_dir`, and mirrors events as sanitized NDJSON
frames on a private stdout descriptor. Everything the SDK prints goes to
/dev/null so protocol frames can never be polluted or leak secrets.
"""

from __future__ import annotations

import json
import os
import signal
import sys
import threading
from typing import Any

PACKAGE = "seatalk_oapi_sdk"
AUTH_ERROR_HINTS = (
    "auth",
    "token",
    "credential",
    "unauthorized",
    "forbidden",
    "rejected",
    "invalid app",
    "invalid_app",
    "app_secret",
    "401",
    "403",
)
NETWORK_ERROR_HINTS = (
    "dns",
    "resolve",
    "gaierror",
    "timeout",
    "timed out",
    "connection",
    "network",
    "socket",
    "ssl",
    "tls",
    "refused",
    "unreachable",
    "temporary failure",
    "websocketclosed",
)


def classify_connect_error(err: Exception) -> str:
    """Return 'rejected' for credential failures or 'network' for transient errors."""
    text = f"{type(err).__name__} {err}".lower()
    if any(hint in text for hint in AUTH_ERROR_HINTS):
        return "rejected"
    if isinstance(err, (OSError, TimeoutError)) or any(
        hint in text for hint in NETWORK_ERROR_HINTS
    ):
        return "network"
    return "network"


def main() -> int:
    raw_stdout = os.dup(1)
    devnull = os.open(os.devnull, os.O_WRONLY)
    os.dup2(devnull, 1)
    protocol = os.fdopen(raw_stdout, "w", encoding="utf-8", buffering=1)
    emit_lock = threading.Lock()

    secrets: list[str] = []

    def sanitize(value: Any) -> Any:
        text = json.dumps(value, ensure_ascii=False, default=str)
        for secret in secrets:
            if secret:
                text = text.replace(secret, "***")
        return text

    def emit(frame: dict[str, Any]) -> None:
        line = sanitize(frame) + "\n"
        with emit_lock:
            protocol.write(line)
            protocol.flush()

    first = sys.stdin.buffer.readline()
    try:
        config = json.loads(first.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError):
        emit({"type": "ended", "reason": "error", "detail": "invalid bridge config"})
        return 1
    app_id = str(config.get("app_id") or "")
    app_secret = str(config.get("app_secret") or "")
    sdk_dir = str(config.get("sdk_dir") or "")
    if app_secret:
        secrets.append(app_secret)

    if sdk_dir:
        sys.path.append(sdk_dir)
    try:
        sdk = __import__(PACKAGE)
    except Exception as err:  # noqa: BLE001 - report missing SDK to parent
        emit({"type": "sdk_missing", "dir": sdk_dir, "detail": type(err).__name__})
        return 0

    dispatcher = sdk.EventDispatcher()

    def on_event(event: Any) -> None:
        emit(
            {
                "type": "event",
                "data": getattr(event, "data", None),
                "callback_id": getattr(event, "callback_id", ""),
            }
        )

    def on_kick(envelope: Any) -> None:
        emit({"type": "kick", "message": str(getattr(envelope, "message", envelope))})

    def on_invalid_frame(payload: bytes, err: Exception) -> None:
        emit(
            {
                "type": "invalid_frame",
                "bytes": len(payload) if payload is not None else 0,
                "error": type(err).__name__,
            }
        )

    if hasattr(dispatcher, "on_event"):
        dispatcher.on_event(on_event)
    if hasattr(dispatcher, "on_kick"):
        dispatcher.on_kick(on_kick)
    if hasattr(dispatcher, "on_envelope"):
        dispatcher.on_envelope(lambda _envelope: None)
    if hasattr(dispatcher, "on_invalid_frame"):
        dispatcher.on_invalid_frame(on_invalid_frame)

    try:
        client = sdk.Client(app_id, app_secret, dispatcher=dispatcher)
    except Exception as err:  # noqa: BLE001
        emit({"type": "rejected", "message": f"{type(err).__name__}: {err}"})
        return 0

    def on_signal(_signum: int, _frame: Any) -> None:
        try:
            client.close()
        except Exception:  # noqa: BLE001
            pass
        os._exit(0)

    signal.signal(signal.SIGTERM, on_signal)
    signal.signal(signal.SIGINT, on_signal)

    def watch_stdin() -> None:
        try:
            while sys.stdin.buffer.readline():
                pass
        except Exception:  # noqa: BLE001
            pass
        try:
            client.close()
        except Exception:  # noqa: BLE001
            pass
        os._exit(0)

    threading.Thread(target=watch_stdin, daemon=True).start()

    try:
        client.connect()
    except Exception as err:  # noqa: BLE001
        kind = classify_connect_error(err)
        detail = f"{type(err).__name__}: {err}"
        if kind == "rejected":
            emit({"type": "rejected", "message": detail})
        else:
            emit({"type": "ended", "reason": "network", "detail": detail})
        return 0

    emit({"type": "loaded"})
    emit({"type": "connected"})
    try:
        client.listen()
    except Exception as err:  # noqa: BLE001
        name = type(err).__name__
        if name == "KickError":
            emit({"type": "ended", "reason": "kicked", "detail": getattr(err, "message", str(err))})
        elif name == "WebSocketClosedError":
            emit({"type": "ended", "reason": "network", "detail": str(getattr(err, "reason", err))})
        else:
            emit({"type": "ended", "reason": "error", "detail": f"{name}: {err}"})
    finally:
        try:
            client.close()
        except Exception:  # noqa: BLE001
            pass
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
