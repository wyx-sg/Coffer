"""The agent's real ``PATH``: what a program a user runs from a terminal sees.

The daemon's own ``PATH`` is often the truncated one a GUI launch gets, so a
program is looked up on the user's login-shell ``PATH`` merged with the
inherited one. Kind-agnostic: agent detection finds an agent's program on it
and MCP servers' launchers are looked up on it.
"""

from __future__ import annotations

import os
import shutil
import threading
from collections.abc import Callable

from coffer.infrastructure.platform.process import login_shell_path

#: The login shell's ``PATH``, per lookup function, shared across the process.
_SHELL_PATHS: dict[Callable[[], str], str] = {}
_SHELL_LOCK = threading.Lock()


class UserPath:
    """The agent's real ``PATH``: the login shell's entries, then any inherited
    entry the shell did not list. Asked of the shell once per process — the
    directories a user keeps tools in rarely move, and a program installed
    into one of them later is still found, because the lookup itself is made
    on every probe. The login shell's answer is shared by every instance in
    the process; the inherited ``PATH`` is read at each call."""

    def __init__(self, shell_path: Callable[[], str] = login_shell_path) -> None:
        self._shell_path = shell_path

    def __call__(self) -> str:
        with _SHELL_LOCK:
            shell = _SHELL_PATHS.get(self._shell_path)
            if shell is None:
                shell = self._shell_path()
                _SHELL_PATHS[self._shell_path] = shell
        return _merge(shell, os.environ.get("PATH", ""))


def which_on_user_path(program: str) -> str | None:
    """``shutil.which`` on the agent's real ``PATH`` rather than the daemon's
    own, which a GUI launch truncates — so a program the person runs from a
    terminal is found (and started) by Coffer too."""
    return shutil.which(program, path=UserPath()())


def _merge(first: str, second: str) -> str:
    seen: list[str] = []
    for entry in (*first.split(os.pathsep), *second.split(os.pathsep)):
        if entry and entry not in seen:
            seen.append(entry)
    return os.pathsep.join(seen)


def user_path_env() -> dict[str, str]:
    """``PATH`` set to the agent's real ``PATH``, for an agent Coffer starts.

    MCP servers' launchers and agent programs are checked on this ``PATH``,
    so an agent Coffer starts
    for a conversation gets the same one: a daemon whose own ``PATH`` is stale
    (a launchd plist written before the person's shell changed, or a GUI
    launch whose login-shell probe timed out) would otherwise hand its agents
    a ``PATH`` on which a command the page calls ready is not found.
    Empty when the daemon's own ``PATH`` already is that one, so the agent's
    environment is left as it was. Blocking the first time in a process (it
    asks the login shell)."""
    path = UserPath()()
    return {} if path == os.environ.get("PATH", "") else {"PATH": path}


__all__ = ["UserPath", "user_path_env", "which_on_user_path"]
