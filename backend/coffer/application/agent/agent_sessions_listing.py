"""AgentSessionsListing — every channel conversation in one list.

Spec agent-registry "List every agent's sessions in one list". The conversation
index is the one source: a channel conversation carries its channel binding and
may have no native session yet. Each row comes from
:class:`ChannelConversationIndex` (satisfied at the composition root by the
chat kind), newest activity first; ``source`` narrows by channel uids,
``agent`` by agent keys and ``q`` by title or working directory.
"""

from __future__ import annotations

from collections.abc import Sequence
from dataclasses import dataclass
from datetime import datetime
from typing import Protocol

from coffer.domain.agent.native_sessions import SessionConversation
from coffer.domain.pagination import Page


@dataclass(frozen=True)
class ListedSession:
    """One row of the cross-agent list. ``session_id`` is ``None`` for a channel
    conversation on which no turn has run."""

    agent_key: str
    session_id: str | None
    title: str
    cwd: str | None
    created_at: datetime | None
    last_activity_at: datetime | None
    conversation: SessionConversation | None = None


@dataclass(frozen=True)
class AgentSessionsPage(Page[ListedSession]):
    """A page of the merged channel-conversation list."""


class ChannelConversationIndex(Protocol):
    """The channel conversations of the conversation index as list rows.

    Declared here by the kind that consumes it; the composition root satisfies
    it with the chat kind's service so this kind never imports it.
    """

    async def page(
        self,
        *,
        limit: int,
        cursor: str | None,
        q: str | None,
        channels: Sequence[str],
        agents: Sequence[str],
    ) -> Page[ListedSession]: ...


def _tokens(csv: str | None) -> list[str]:
    return sorted({t for t in (p.strip() for p in (csv or "").split(",")) if t})


class AgentSessionsListing:
    """The filtered, paged list of every channel conversation."""

    def __init__(self, *, index: ChannelConversationIndex | None = None) -> None:
        self._index = index

    async def list(
        self,
        *,
        limit: int = 50,
        cursor: str | None = None,
        q: str | None = None,
        source: str | None = None,
        agent: str | None = None,
    ) -> AgentSessionsPage:
        """One page, newest activity first. Raises ``CursorInvalid`` for a cursor
        issued for other filters."""
        if self._index is None:
            return AgentSessionsPage(items=[], next_cursor=None)
        query = (q or "").strip() or None
        channels = _tokens(source)
        agent_keys = _tokens(agent)
        page = await self._index.page(
            limit=limit, cursor=cursor, q=query, channels=channels, agents=agent_keys
        )
        return AgentSessionsPage(items=page.items, next_cursor=page.next_cursor)


__all__ = [
    "AgentSessionsListing",
    "AgentSessionsPage",
    "ChannelConversationIndex",
    "ListedSession",
]
