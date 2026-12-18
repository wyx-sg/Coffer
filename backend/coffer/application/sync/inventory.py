"""Each agent registered on this machine, for this machine's descriptor.

The descriptor names the agents on the machine so a person on a new machine can
see what is installed here (spec vault-sync "Carry the descriptor fields").
"""

from __future__ import annotations

from typing import Protocol

from coffer.domain.resource import Resource
from coffer.domain.sync.machine import AgentInventory


class _Agents(Protocol):
    async def list(self, *, kind: str) -> list[Resource]: ...


class AgentInventoryService:
    """Implements ``service_ports.AgentInventoryPort`` over the agent kind's rows."""

    def __init__(self, agents: _Agents) -> None:
        self._agents = agents

    async def inventory(self) -> list[AgentInventory]:
        out: list[AgentInventory] = []
        for resource in await self._agents.list(kind="agent"):
            agent_type = str(resource.config.get("type") or resource.name)
            out.append(AgentInventory(type=agent_type, name=resource.name))
        return out


__all__ = ["AgentInventoryService"]
