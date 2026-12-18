"""OpenCode's own sessions, changed through its own command.

The channel conversation index is the one listing; this adapter only renames
and deletes a session a channel conversation points at. OpenCode has its own
``opencode session delete`` command and no rename command.
"""

from __future__ import annotations

import asyncio
import contextlib
import os
import pathlib
import sqlite3
from collections.abc import Callable

from coffer.domain.agent.native_sessions import (
    NativeSessionInvalid,
    NativeSessionNotFound,
)

_DELETE_TIMEOUT_S = 60.0


# --- OpenCode ---------------------------------------------------------------


def opencode_data_dir(env: dict[str, str] | None = None) -> pathlib.Path:
    """OpenCode's data folder: ``$XDG_DATA_HOME/opencode`` or
    ``~/.local/share/opencode``."""
    source = os.environ if env is None else env
    base = source.get("XDG_DATA_HOME") or str(pathlib.Path.home() / ".local" / "share")
    return pathlib.Path(base) / "opencode"


def _read_only(db: pathlib.Path) -> sqlite3.Connection:
    return sqlite3.connect(f"{db.resolve().as_uri()}?mode=ro", uri=True, timeout=5)


def _opencode_table(conn: sqlite3.Connection) -> str | None:
    names = {r[0] for r in conn.execute("SELECT name FROM sqlite_master WHERE type='table'")}
    for table in ("session_v2", "session"):
        if table in names:
            return table
    return None


def _opencode_is_v2(db: pathlib.Path) -> bool:
    try:
        with contextlib.closing(_read_only(db)) as conn:
            return _opencode_table(conn) == "session_v2"
    except sqlite3.Error:
        return False


class OpenCodeNativeSessions:
    """``NativeSessionSource`` for OpenCode."""

    def __init__(
        self,
        *,
        which: Callable[[str], str | None],
        env: Callable[[], dict[str, str]],
        data_dir: Callable[[], pathlib.Path] = opencode_data_dir,
    ) -> None:
        self._which = which
        self._env = env
        self._data_dir = data_dir

    def _db(self) -> pathlib.Path:
        return self._data_dir() / "opencode.db"

    async def rename(self, config_dir: pathlib.Path, session_id: str, title: str) -> None:
        return  # OpenCode has no command to rename a session

    async def delete(self, config_dir: pathlib.Path, session_id: str) -> None:
        binary = self._which("opencode")
        if binary is None:
            raise NativeSessionInvalid("OpenCode is not installed")
        argv = [binary, "session", "delete"]
        # 2.x runs its commands against a background service unless told
        # otherwise; ``--standalone`` keeps the delete in this one process.
        if await asyncio.to_thread(_opencode_is_v2, self._db()):
            argv.append("--standalone")
        argv.append(session_id)
        proc = await asyncio.create_subprocess_exec(
            *argv,
            stdin=asyncio.subprocess.DEVNULL,
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.STDOUT,
            env={**os.environ, **self._env(), "OPENCODE_CONFIG_DIR": str(config_dir)},
        )
        try:
            out, _ = await asyncio.wait_for(proc.communicate(), _DELETE_TIMEOUT_S)
        except TimeoutError as exc:
            proc.kill()
            await proc.wait()
            raise NativeSessionInvalid("OpenCode did not answer the delete in time") from exc
        if proc.returncode == 0:
            return
        text = out.decode("utf-8", "replace")
        if "not found" in text.lower():
            raise NativeSessionNotFound(session_id)
        raise NativeSessionInvalid(text.strip().splitlines()[-1] if text.strip() else "failed")


__all__ = [
    "OpenCodeNativeSessions",
    "opencode_data_dir",
]
