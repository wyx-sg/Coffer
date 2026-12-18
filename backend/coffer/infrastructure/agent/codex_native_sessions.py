"""Codex's own sessions (threads), renamed and deleted through ``codex app-server``.

Coffer asks Codex, as ``codex_rpc_models`` does for models: spawn the app-server
the turns use, run the ``initialize`` handshake, make one call, tear the
process down. ``thread/name/set`` renames and ``thread/delete`` deletes. The
listing comes from the channel conversation index, not from Codex's store.

The transport is injected: ``infrastructure/agent`` may not import
``infrastructure/chat``, so the composition root hands in the chat package's
production factory (``default_app_server_session``) and tests hand in a fake
peer. The process runs under the agent's own ``CODEX_HOME`` when its config dir
is not the default ``~/.codex``.
"""

from __future__ import annotations

import asyncio
import contextlib
import os
import pathlib
from collections.abc import Callable
from typing import Any, Protocol

from coffer.domain.agent.home_env import home_env
from coffer.domain.agent.native_sessions import (
    NativeSessionBusy,
    NativeSessionInvalid,
    NativeSessionNotFound,
)
from coffer.domain.agent.types import AgentType
from coffer.domain.errors import UpstreamTimeout, UpstreamUnavailable

#: What Coffer calls itself in the app-server handshake (the turns' value).
_CLIENT_INFO = {"name": "coffer", "title": None, "version": "0"}

#: A wedged CLI must not hold a request open.
_TIMEOUT_SECONDS = 20.0


class _Rpc(Protocol):
    async def request(self, method: str, params: dict[str, Any]) -> dict[str, Any]: ...

    async def notify(self, method: str, params: dict[str, Any] | None = None) -> None: ...


class _Session(Protocol):
    @property
    def rpc(self) -> _Rpc: ...

    async def start(self) -> None: ...

    async def close(self) -> None: ...


#: ``(cwd, env) -> session`` — the chat package's ``default_app_server_session``.
SessionFactory = Callable[[str, dict[str, str] | None], _Session]


class CodexNativeSessions:
    """``NativeSessionSource`` for Codex."""

    def __init__(self, session_factory: SessionFactory, *, timeout: float = _TIMEOUT_SECONDS):
        self._session_factory = session_factory
        self._timeout = timeout

    async def rename(self, config_dir: pathlib.Path, session_id: str, title: str) -> None:
        await self._call(
            config_dir, "thread/name/set", {"threadId": session_id, "name": title}, session_id
        )

    async def delete(self, config_dir: pathlib.Path, session_id: str) -> None:
        await self._call(config_dir, "thread/delete", {"threadId": session_id}, session_id)

    # --- internals -----------------------------------------------------------

    async def _call(
        self,
        config_dir: pathlib.Path,
        method: str,
        params: dict[str, Any],
        session_id: str | None = None,
    ) -> dict[str, Any]:
        """Spawn, handshake, one request, tear down; failures become domain errors."""
        try:
            session = self._session_factory(_cwd(config_dir), _env(config_dir))
        except Exception as exc:  # most often: codex is not installed
            raise UpstreamUnavailable(f"codex is not available: {exc}") from exc
        try:
            return await asyncio.wait_for(self._run(session, method, params), self._timeout)
        except TimeoutError as exc:
            raise UpstreamTimeout(f"codex did not answer {method}") from exc
        except Exception as exc:
            raise _domain_error(exc, session_id) from exc
        finally:
            # The process must not outlive the call, even when it was cancelled.
            with contextlib.suppress(Exception):
                await session.close()

    @staticmethod
    async def _run(session: _Session, method: str, params: dict[str, Any]) -> dict[str, Any]:
        await session.start()
        rpc = session.rpc
        # The exact handshake codex_agent runs before any thread call.
        await rpc.request("initialize", {"clientInfo": _CLIENT_INFO, "capabilities": None})
        await rpc.notify("initialized")
        return await rpc.request(method, params)


def _domain_error(exc: Exception, session_id: str | None) -> Exception:
    """An RPC refusal about a missing thread is a 404, one about a thread another
    process is writing to (a Codex App window, a terminal) is a 409; anything
    else is codex being unavailable. Duck-typed on ``rpc_message`` so this module need not
    import the chat package's ``CodexRpcError``."""
    message = getattr(exc, "rpc_message", None)
    if isinstance(message, str):
        lowered = message.lower()
        if session_id is not None and ("not found" in lowered or "no thread" in lowered):
            return NativeSessionNotFound(session_id)
        if session_id is not None and "active writer" in lowered:
            return NativeSessionBusy(message)
        if "invalid" in lowered and session_id is not None:
            return NativeSessionInvalid(message)
    return UpstreamUnavailable(f"codex app-server failed: {exc}")


def _env(config_dir: pathlib.Path) -> dict[str, str] | None:
    """The daemon's environment plus ``CODEX_HOME`` for a non-default config dir
    (the spawn REPLACES the environment, so overrides are merged); ``None``
    inherits unchanged."""
    overrides = home_env(AgentType.CODEX, config_dir)
    return {**os.environ, **overrides} if overrides else None


def _cwd(config_dir: pathlib.Path) -> str:
    """The process must start somewhere that exists; the thread calls need no
    project context."""
    with contextlib.suppress(OSError):
        if config_dir.is_dir():
            return str(config_dir)
    return str(pathlib.Path.home())


__all__ = ["CodexNativeSessions", "SessionFactory"]
