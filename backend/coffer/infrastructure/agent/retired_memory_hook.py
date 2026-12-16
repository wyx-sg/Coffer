"""One-time removal of the session-start hook earlier builds installed (spec
agent-registry "Remove the retired session-start hook once").

Earlier builds put one hook of Coffer's into every agent that runs hooks:
``<coffer> memory session-start`` under ``SessionStart``, in Claude Code's
``settings.json`` and Codex's ``hooks.json``. The memory layer is gone, so the
command no longer exists and the hook only fails. At a daemon start this takes
every such entry out of each registered agent's hook-carrying files (the
descriptor's ``hook_source_keys``), under any CLI path, and leaves every other
hook and key as it was; a hook event or list is dropped only when removing
Coffer's entry left it empty. A file with no such entry is not rewritten, and
one that is rewritten goes through :class:`ConfigFileStore`, which backs it up
first and refuses a file that changed underneath (ADR
writing-agent-native-config-safely).

Idempotent and cheap, so it runs at every start until a later release deletes
it (``docs/TODO.md``); a failure is logged and never stops the daemon.
"""

from __future__ import annotations

import json
import logging
import pathlib
import shlex
from collections.abc import Iterable
from typing import Any, Protocol

from coffer.domain.agent.config import AgentConfig
from coffer.domain.agent.config_files import spec_for
from coffer.domain.agent.descriptor import descriptor_for
from coffer.domain.resource import Resource

log = logging.getLogger(__name__)

#: The words that made a hook command Coffer's: ``<coffer> memory session-start``.
RETIRED_SUBCOMMAND = ("memory", "session-start")


class _Store(Protocol):
    def read_text(self, path: pathlib.Path) -> str | None: ...
    def write_text_atomic(
        self, path: pathlib.Path, text: str, *, expected_fingerprint: str | None = None
    ) -> None: ...
    def fingerprint(self, text: str | None) -> str: ...


def is_retired_hook(command: object) -> bool:
    """Whether a hook command runs ``memory session-start`` after some program."""
    if not isinstance(command, str):
        return False
    try:
        words = shlex.split(command)
    except ValueError:
        return False
    n = len(RETIRED_SUBCOMMAND)
    return any(tuple(words[i : i + n]) == RETIRED_SUBCOMMAND for i in range(1, len(words) - n + 1))


def _without_retired(groups: list[Any]) -> tuple[list[Any], bool]:
    """``groups`` with every retired hook taken out; whether any was."""
    kept: list[Any] = []
    removed = False
    for group in groups:
        hooks = group.get("hooks") if isinstance(group, dict) else None
        if not isinstance(hooks, list):
            kept.append(group)
            continue
        others = [
            h for h in hooks if not (isinstance(h, dict) and is_retired_hook(h.get("command")))
        ]
        if len(others) == len(hooks):
            kept.append(group)
            continue
        removed = True
        if others:
            kept.append({**group, "hooks": others})
    return kept, removed


def strip_retired_hooks(text: str | None) -> str | None:
    """``text`` without Coffer's retired hook, or ``None`` when it holds none
    (or is not a JSON object, which is left alone)."""
    if not text or not text.strip():
        return None
    try:
        doc = json.loads(text)
    except ValueError:
        return None
    if not isinstance(doc, dict) or not isinstance(doc.get("hooks"), dict):
        return None
    hooks: dict[str, Any] = dict(doc["hooks"])
    changed = False
    for event, groups in list(hooks.items()):
        if not isinstance(groups, list):
            continue
        kept, removed = _without_retired(groups)
        if not removed:
            continue
        changed = True
        if kept:
            hooks[event] = kept
        else:
            del hooks[event]
    if not changed:
        return None
    if hooks:
        doc["hooks"] = hooks
    else:
        del doc["hooks"]
    return json.dumps(doc, indent=2, ensure_ascii=False) + "\n"


def _hook_files(rows: Iterable[Resource]) -> list[pathlib.Path]:
    files: list[pathlib.Path] = []
    for row in rows:
        try:
            cfg = AgentConfig.model_validate(row.config)
            descriptor = descriptor_for(cfg.type)
            config_dir = cfg.resolved_config_dir()
            for key in descriptor.hook_source_keys:
                path = spec_for(cfg.type, key, config_dir).path
                if path not in files:
                    files.append(path)
        except Exception:
            log.warning("agent.retired_hook.unreadable_agent uid=%s", row.uid, exc_info=True)
    return files


def remove_retired_hooks(rows: Iterable[Resource], store: _Store) -> list[pathlib.Path]:
    """Take Coffer's retired session-start hook out of every registered
    agent's hook files (blocking; run it in a thread). The files rewritten."""
    changed: list[pathlib.Path] = []
    for path in _hook_files(rows):
        try:
            before = store.read_text(path)
            after = strip_retired_hooks(before)
            if after is None:
                continue
            store.write_text_atomic(path, after, expected_fingerprint=store.fingerprint(before))
            changed.append(path)
            log.info("agent.retired_hook.removed path=%s", path)
        except Exception:
            log.warning("agent.retired_hook.remove_failed path=%s", path, exc_info=True)
    return changed


__all__ = ["RETIRED_SUBCOMMAND", "is_retired_hook", "remove_retired_hooks", "strip_retired_hooks"]
