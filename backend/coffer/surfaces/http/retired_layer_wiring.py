"""The two one-time startup steps the removal of the memory layer left behind
(OpenSpec change ``remove-memory``).

- Coffer's retired ``coffer memory session-start`` hook is taken out of every
  registered agent's hook files (spec agent-registry "Remove the retired
  session-start hook once"; ``infrastructure/agent/retired_memory_hook``).
- ``vault/memory/`` is moved into a knowledge collection, or removed when it
  holds no file (spec knowledge "Move the memory hub into a knowledge
  collection once"; ``infrastructure/knowledge/memory_hub_move``).

Both are idempotent and do nothing once their old state is gone; a later
release deletes them (``docs/TODO.md``). Each failure is logged and never
stops the daemon. The lifespan runs this before the background workers start,
so the hub has moved before the knowledge sweep's first round.
"""

from __future__ import annotations

import asyncio
import logging
from typing import Protocol

from coffer.application.resource_service import ResourceService
from coffer.domain.resource import Resource
from coffer.infrastructure.agent.config_file_store import ConfigFileStore
from coffer.infrastructure.agent.retired_memory_hook import remove_retired_hooks
from coffer.infrastructure.knowledge.memory_hub_move import move_memory_hub
from coffer.infrastructure.vault.instance import vault_writer
from coffer.infrastructure.vault.resource_files import ResourceFiles

_log = logging.getLogger(__name__)


class _Agents(Protocol):
    async def list(self) -> list[Resource]: ...


async def retire_memory_layer(
    *, agents: _Agents, resources: ResourceService, files: ResourceFiles
) -> None:
    """Run both steps: the retired hook first, then the hub."""
    try:
        rows = await agents.list()
        await asyncio.to_thread(remove_retired_hooks, rows, ConfigFileStore())
    except Exception:
        _log.warning("agent.retired_hook.step_failed", exc_info=True)
    try:
        taken = [r.name for r in await resources.list(kind="knowledge")]
        await asyncio.to_thread(move_memory_hub, writer=vault_writer(), files=files, taken=taken)
    except Exception:
        _log.warning("knowledge.memory_hub.move_failed", exc_info=True)


__all__ = ["retire_memory_layer"]
