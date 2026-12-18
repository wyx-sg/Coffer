"""The one-time startup cleanup steps earlier builds left behind.

- Local ``scheduled_task`` resource records under
  ``~/.coffer/local/resources/scheduled_task/`` are deleted after the scheduled
  tasks feature was removed.
- Coffer's retired ``coffer memory session-start`` hook is taken out of every
  registered agent's hook files (spec agent-registry "Remove the retired
  session-start hook once"; ``infrastructure/agent/retired_memory_hook``).
- ``vault/memory/`` is moved into a knowledge collection, or removed when it
  holds no file (spec knowledge "Move the memory hub into a knowledge
  collection once"; ``infrastructure/knowledge/memory_hub_move``).

All are idempotent and do nothing once their old state is gone; a later
release deletes them (``docs/TODO.md``). Each failure is logged and never
stops the daemon. The lifespan runs this before the background workers start,
so the hub has moved before the knowledge sweep's first round.
"""

from __future__ import annotations

import asyncio
import contextlib
import logging
from typing import Protocol

from coffer.application.resource_service import ResourceService
from coffer.domain.resource import Resource
from coffer.domain.vault.layout import RESOURCES, StorageClass
from coffer.infrastructure.agent.config_file_store import ConfigFileStore
from coffer.infrastructure.agent.retired_memory_hook import remove_retired_hooks
from coffer.infrastructure.knowledge.memory_hub_move import move_memory_hub
from coffer.infrastructure.vault.instance import vault_writer
from coffer.infrastructure.vault.resource_files import ResourceFiles

_log = logging.getLogger(__name__)


class _Agents(Protocol):
    async def list(self) -> list[Resource]: ...


def _remove_scheduled_task_records(files: ResourceFiles) -> None:
    """Delete the leftover scheduled-task resource records, one log line each."""
    local_root = files.root(StorageClass.LOCAL)
    directory = local_root / RESOURCES / "scheduled_task"
    try:
        if not directory.is_dir() or directory.is_symlink():
            return
        records = sorted(
            path for path in directory.rglob("*") if path.is_file() or path.is_symlink()
        )
    except OSError:
        _log.warning(
            "retired.scheduled_task_resource.list_failed path=%s", directory, exc_info=True
        )
        return
    for path in records:
        try:
            path.unlink()
            files.disk_changed(StorageClass.LOCAL, path.relative_to(local_root).as_posix())
        except Exception:
            _log.warning(
                "retired.scheduled_task_resource.remove_failed path=%s", path, exc_info=True
            )
            continue
        _log.info("retired.scheduled_task_resource.removed path=%s", path)
    for folder in sorted(
        (path for path in directory.rglob("*") if path.is_dir() and not path.is_symlink()),
        key=lambda path: len(path.parts),
        reverse=True,
    ):
        with contextlib.suppress(OSError):
            folder.rmdir()
    with contextlib.suppress(OSError):
        directory.rmdir()


async def retire_memory_layer(
    *, agents: _Agents, resources: ResourceService, files: ResourceFiles
) -> None:
    """Run the one-time startup cleanup steps for removed layers."""
    store = ConfigFileStore()
    try:
        await asyncio.to_thread(_remove_scheduled_task_records, files)
    except Exception:
        _log.warning("retired.scheduled_task_resource.step_failed", exc_info=True)
    try:
        rows = await agents.list()
        await asyncio.to_thread(remove_retired_hooks, rows, store)
    except Exception:
        _log.warning("agent.retired_hook.step_failed", exc_info=True)
    try:
        taken = [r.name for r in await resources.list(kind="knowledge")]
        await asyncio.to_thread(move_memory_hub, writer=vault_writer(), files=files, taken=taken)
    except Exception:
        _log.warning("knowledge.memory_hub.move_failed", exc_info=True)


__all__ = ["retire_memory_layer"]
