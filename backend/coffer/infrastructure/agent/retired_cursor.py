"""One-time removal of the Cursor integration earlier builds wrote.

Cursor is no longer a supported agent. At startup this removes only what
Coffer itself wrote for it:

- the ``coffer`` MCP entry in ``~/.cursor/mcp.json`` (the command points at
  Coffer's ``coffer-mcp-shim``), written through :class:`ConfigFileStore` so
  the prior file is backed up first and the user's other entries are kept;
- directory links under ``~/.cursor/skills`` whose target is inside Coffer's
  skill stores (``~/.coffer/vault/skills`` or ``~/.coffer/derived/skills``).

It is idempotent and silent once the old state is gone; a failure is logged
and never stops the daemon.
"""

from __future__ import annotations

import json
import logging
import os
import pathlib
from typing import Any, Protocol

from coffer.infrastructure.vault.home import derived_root, vault_root

log = logging.getLogger(__name__)

COFFER_SERVER_KEY = "coffer"
COFFER_SHIM_NAME = "coffer-mcp-shim"


class _Store(Protocol):
    def read_text(self, path: pathlib.Path) -> str | None: ...
    def write_text_atomic(
        self, path: pathlib.Path, text: str, *, expected_fingerprint: str | None = None
    ) -> None: ...
    def fingerprint(self, text: str | None) -> str: ...


def is_coffer_mcp_entry(entry: object) -> bool:
    """Whether ``entry`` is the command-map Coffer wrote into Cursor's config."""
    if not isinstance(entry, dict):
        return False
    command = entry.get("command")
    executable = command[0] if isinstance(command, list) and command else command
    if not isinstance(executable, str):
        return False
    return pathlib.PurePath(executable).name in {COFFER_SHIM_NAME, f"{COFFER_SHIM_NAME}.exe"}


def strip_coffer_mcp_entry(text: str | None) -> str | None:
    """``text`` without Coffer's Cursor MCP entry, or ``None`` when it holds
    none (or cannot be read as a JSON object, which is left alone)."""
    if not text or not text.strip():
        return None
    try:
        doc: Any = json.loads(text)
    except ValueError:
        return None
    if not isinstance(doc, dict):
        return None
    servers = doc.get("mcpServers")
    if not isinstance(servers, dict) or COFFER_SERVER_KEY not in servers:
        return None
    if not is_coffer_mcp_entry(servers[COFFER_SERVER_KEY]):
        return None
    del servers[COFFER_SERVER_KEY]
    return json.dumps(doc, indent=2, ensure_ascii=False) + "\n"


def _home() -> pathlib.Path:
    return pathlib.Path(os.environ.get("HOME", "~")).expanduser()


def _inside(target: pathlib.Path, root: pathlib.Path) -> bool:
    try:
        target.relative_to(root)
    except ValueError:
        return False
    return True


def _coffer_skill_target(link: pathlib.Path, *, home: pathlib.Path) -> pathlib.Path | None:
    """The link's target when it is a directory link into Coffer's skill stores."""
    try:
        target = link.resolve(strict=False)
    except (OSError, RuntimeError):
        return None
    for root in (vault_root(home) / "skills", derived_root(home) / "skills"):
        if _inside(target, root.resolve()):
            return target
    return None


def remove_retired_cursor_state(store: _Store, *, home: pathlib.Path | None = None) -> None:
    """Remove Coffer's Cursor MCP entry and skill links (blocking)."""
    base = _home() if home is None else home
    cursor_dir = base / ".cursor"

    mcp_path = cursor_dir / "mcp.json"
    try:
        before = store.read_text(mcp_path)
        after = strip_coffer_mcp_entry(before)
        if after is not None:
            store.write_text_atomic(mcp_path, after, expected_fingerprint=store.fingerprint(before))
            log.info("agent.retired_cursor_mcp.removed path=%s", mcp_path)
    except Exception:
        log.warning("agent.retired_cursor_mcp.remove_failed path=%s", mcp_path, exc_info=True)

    skills_dir = cursor_dir / "skills"
    try:
        if not skills_dir.is_dir() or skills_dir.is_symlink():
            return
        entries = sorted(skills_dir.iterdir())
    except OSError:
        log.warning("agent.retired_cursor_skills.list_failed path=%s", skills_dir, exc_info=True)
        return
    for link in entries:
        if not link.is_symlink():
            continue
        target = _coffer_skill_target(link, home=base)
        if target is None:
            continue
        try:
            link.unlink()
            log.info("agent.retired_cursor_skill_link.removed path=%s target=%s", link, target)
        except OSError:
            log.warning(
                "agent.retired_cursor_skill_link.remove_failed path=%s", link, exc_info=True
            )


__all__ = ["is_coffer_mcp_entry", "remove_retired_cursor_state", "strip_coffer_mcp_entry"]
