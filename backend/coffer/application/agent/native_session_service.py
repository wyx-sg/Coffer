"""NativeSessionService — rename and delete an agent's own sessions.

The agents keep their conversations themselves, so this service holds none: it
resolves the registered agent to its type and config dir and hands the work to
the per-type :class:`NativeSessionSource` (infrastructure — the Claude Agent SDK,
a short-lived ``codex app-server``, OpenCode's own command). The channel
conversation index is the one listing; this service only changes a session the
conversation points at.

Nothing here is audited: rename and delete are the agent's own act on its own
record (spec agent-registry "Audit every agent lifecycle event", "Rename and
delete a native session through the agent").

A session that a channel conversation points at is joined to it through the
:class:`SessionConversations` port, which the composition root satisfies with
the turn platform (this kind never imports it).
"""

from __future__ import annotations

import pathlib
from collections.abc import Mapping
from typing import Protocol

from coffer.domain.agent.config import AgentConfig
from coffer.domain.agent.native_sessions import (
    NativeSessionInvalid,
    UnsupportedAgentType,
    is_session_id,
)
from coffer.domain.agent.types import AgentType
from coffer.domain.resource import Resource


class NativeSessionSource(Protocol):
    """One agent type's sessions, changed through the agent itself.

    Implemented in ``infrastructure/agent`` (``claude_native_sessions``,
    ``codex_native_sessions``, ``cli_native_sessions``). ``rename`` and
    ``delete`` raise ``NativeSessionNotFound`` / ``NativeSessionInvalid``.
    """

    async def rename(self, config_dir: pathlib.Path, session_id: str, title: str) -> None: ...

    async def delete(self, config_dir: pathlib.Path, session_id: str) -> None: ...


class SessionConversations(Protocol):
    """The turn platform's conversations, as the sessions service needs them.

    Declared here by the kind that consumes it; the composition root satisfies
    it so this kind never imports the chat kind.
    """

    async def retitle(self, session_id: str, title: str) -> None:
        """Give the conversation pointing at the session that title (no-op when
        none does)."""
        ...

    async def forget(self, session_id: str) -> None:
        """Cancel any turn in flight on the session and remove the conversation's
        index row (no-op when no conversation points at it)."""
        ...


class _AgentLookup(Protocol):
    async def get(self, uid: str) -> Resource: ...


class NativeSessionService:
    """An agent's native sessions, through the source for its type."""

    def __init__(
        self,
        *,
        agent_service: _AgentLookup,
        sources: Mapping[AgentType, NativeSessionSource],
        conversations: SessionConversations | None = None,
    ) -> None:
        self._agents = agent_service
        self._sources = sources
        self._conversations = conversations

    def link_conversations(self, conversations: SessionConversations | None) -> None:
        """Called by the composition root once the turn platform is wired."""
        self._conversations = conversations

    async def rename(
        self, agent_uid: str, session_id: str, title: str, *, sync_index: bool = True
    ) -> None:
        """Give the session a new title, in the agent's own store; a conversation
        pointing at it takes the title too (``sync_index=False`` when the caller
        is that conversation's owner and sets the index row itself)."""
        _require_id(session_id)
        clean = title.strip()
        if not clean:
            raise NativeSessionInvalid("title must not be empty")
        _agent, cfg, source = await self._resolve(agent_uid)
        await source.rename(cfg.resolved_config_dir(), session_id, clean)
        if sync_index and self._conversations is not None:
            await self._conversations.retitle(session_id, clean)

    async def delete(self, agent_uid: str, session_id: str, *, sync_index: bool = True) -> None:
        """Delete the session from the agent's own store (permanent); a
        conversation pointing at it loses its turn and its index row
        (``sync_index=False`` when the caller owns that conversation and removes
        the row itself). Nothing of Coffer's changes when the agent refuses."""
        _require_id(session_id)
        _agent, cfg, source = await self._resolve(agent_uid)
        await source.delete(cfg.resolved_config_dir(), session_id)
        if sync_index and self._conversations is not None:
            await self._conversations.forget(session_id)

    async def _resolve(self, agent_uid: str) -> tuple[Resource, AgentConfig, NativeSessionSource]:
        agent = await self._agents.get(agent_uid)
        cfg = AgentConfig.model_validate(agent.config)
        source = self._sources.get(cfg.type)
        if source is None:
            raise UnsupportedAgentType(cfg.type.value)
        return agent, cfg, source


def _require_id(session_id: str) -> None:
    if not is_session_id(session_id):
        raise NativeSessionInvalid(f"not a session id: {session_id!r}")


__all__ = ["NativeSessionService", "NativeSessionSource", "SessionConversations"]
