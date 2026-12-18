"""Claude Code's own sessions, renamed and deleted through the Claude Agent SDK.

``rename_session`` and ``delete_session`` change the agent's own store. The
listing comes from the channel conversation index, not from the agent's local
store. The SDK locates sessions through ``CLAUDE_CONFIG_DIR`` in
``os.environ``. A registered agent whose config directory is not ``~/.claude``
therefore gets the variable set around the call, under one module lock (the
environment is process wide) and restored afterwards. The SDK calls block on
disk, so each runs in a worker thread.
"""

from __future__ import annotations

import asyncio
import os
import pathlib
import threading
from collections.abc import Callable, Iterator
from contextlib import contextmanager

import claude_agent_sdk

from coffer.domain.agent.home_env import home_env
from coffer.domain.agent.native_sessions import (
    NativeSessionInvalid,
    NativeSessionNotFound,
)
from coffer.domain.agent.types import AgentType

#: Serialises every SDK call that needs a non-default ``CLAUDE_CONFIG_DIR``:
#: ``os.environ`` is shared by the whole daemon.
_ENV_LOCK = threading.Lock()


@contextmanager
def _config_dir_env(config_dir: pathlib.Path) -> Iterator[None]:
    """Point ``CLAUDE_CONFIG_DIR`` at *config_dir* for the block, then restore."""
    overrides = home_env(AgentType.CLAUDE_CODE, config_dir)
    if not overrides:
        yield
        return
    with _ENV_LOCK:
        saved = {name: os.environ.get(name) for name in overrides}
        os.environ.update(overrides)
        try:
            yield
        finally:
            for name, value in saved.items():
                if value is None:
                    os.environ.pop(name, None)
                else:
                    os.environ[name] = value


class ClaudeNativeSessions:
    """``NativeSessionSource`` for Claude Code.

    The SDK functions are looked up on the SDK module at call time, so a test
    replaces them with ``monkeypatch.setattr(claude_agent_sdk, ...)``.
    """

    async def rename(self, config_dir: pathlib.Path, session_id: str, title: str) -> None:
        await asyncio.to_thread(
            self._call, claude_agent_sdk.rename_session, config_dir, session_id, title
        )

    async def delete(self, config_dir: pathlib.Path, session_id: str) -> None:
        await asyncio.to_thread(self._call, claude_agent_sdk.delete_session, config_dir, session_id)

    @staticmethod
    def _call(fn: Callable[..., None], config_dir: pathlib.Path, *args: str) -> None:
        try:
            with _config_dir_env(config_dir):
                fn(*args)
        except FileNotFoundError as exc:
            raise NativeSessionNotFound(args[0]) from exc
        except ValueError as exc:
            raise NativeSessionInvalid(str(exc)) from exc


__all__ = ["ClaudeNativeSessions"]
