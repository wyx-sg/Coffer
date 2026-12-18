"""/api/v1/agents/{uid}/sessions* — an agent's channel conversations and their sessions.

The channel conversation index is the one listing: every row is a conversation
a Coffer channel opened, carries its channel binding, and may have no native
session yet (no turn has run). ``GET`` searches over title and working directory
and pages by an opaque ``cursor``. ``PATCH`` renames and ``DELETE`` deletes the
native session in the agent's own store for a conversation that has one.

Nothing here is audited (spec agent-registry "Audit every agent lifecycle
event"): the listing is read-only, and rename and delete are the agent's own act
on its own record. Renaming retitles the conversation; deleting cancels the
conversation's turn and removes its index row.

A session id that is not ``[A-Za-z0-9-]{1,128}``, or one the agent rejects as
malformed, is 400; an unknown session is 404; an agent type with no native
session support is 400.
"""

from __future__ import annotations

from datetime import datetime
from typing import Any, Literal

from fastapi import APIRouter, Depends, Query, Response, status
from pydantic import BaseModel, Field

from coffer.application.agent.agent_sessions_listing import AgentSessionsListing, ListedSession
from coffer.application.agent.native_session_service import NativeSessionService
from coffer.domain.agent.config import AgentConfig
from coffer.domain.agent.native_sessions import SessionChannel
from coffer.domain.channel_type import ChannelType
from coffer.surfaces.http.agent_dependencies import get_agent_service
from coffer.surfaces.http.agent_type_path import resolve_agent_path
from coffer.surfaces.http.auth import require_token
from coffer.surfaces.http.workspace_dependencies import (
    get_agent_sessions_listing,
    get_native_session_service,
)

router = APIRouter(
    prefix="/api/v1/agents",
    tags=["agents"],
    dependencies=[Depends(require_token), Depends(resolve_agent_path)],
)


all_router = APIRouter(
    prefix="/api/v1/agent-sessions",
    tags=["agents"],
    dependencies=[Depends(require_token)],
)


class SessionPlaceOut(BaseModel):
    """Which chat and thread of its channel a conversation lives in."""

    chat_kind: Literal["direct", "group"] | None = None
    thread: bool = False
    parallel_mark: str | None = None
    chat_name: str | None = None


class SessionChannelOut(BaseModel):
    """The IM channel a session's conversation is driven from."""

    channel_uid: str
    #: The channel's label now; null when the channel was deleted.
    channel: str | None
    chat_id: str
    #: The channel's type key; null when the channel was deleted.
    platform: ChannelType | None = None
    place: SessionPlaceOut | None = None


class AgentSessionOut(BaseModel):
    """One of the agent's channel conversations as the list shows it."""

    #: Null for a channel conversation on which no turn has run yet.
    session_id: str | None
    title: str
    cwd: str | None = None
    created_at: datetime | None = None
    last_activity_at: datetime | None = None
    #: The channel conversation index row this list row came from.
    conversation_id: str | None = None
    #: A turn is in flight on the conversation right now.
    running: bool = False
    #: The conversation's channel binding.
    channel_binding: SessionChannelOut | None = None


class AgentSessionListResponse(BaseModel):
    """Response for GET /api/v1/agents/{uid}/sessions."""

    sessions: list[AgentSessionOut]
    #: Reads the page after this one; null on the last page.
    next_cursor: str | None
    #: Conversation index pages carry no total count.
    total: int | None


class AgentSessionRowOut(AgentSessionOut):
    """A row of the cross-agent list: the agent's row plus whose it is."""

    #: The agent's key (its type, e.g. ``claude_code``).
    agent_key: str


class AllAgentSessionsResponse(BaseModel):
    """Response for GET /api/v1/agent-sessions."""

    sessions: list[AgentSessionRowOut]
    #: Reads the page after this one; null on the last page.
    next_cursor: str | None


class AgentSessionRename(BaseModel):
    """Body of PATCH /api/v1/agents/{uid}/sessions/{session_id}."""

    title: str = Field(min_length=1, max_length=500)


def _binding(channel: SessionChannel | None) -> SessionChannelOut | None:
    if channel is None:
        return None
    place = channel.place
    return SessionChannelOut(
        channel_uid=channel.channel_uid,
        channel=channel.channel,
        chat_id=channel.chat_id,
        platform=channel.platform,  # type: ignore[arg-type]
        place=(
            SessionPlaceOut(
                chat_kind=place.chat_kind,  # type: ignore[arg-type]
                thread=place.thread,
                parallel_mark=place.parallel_mark,
                chat_name=place.chat_name,
            )
            if place is not None
            else None
        ),
    )


def _session_out(row: ListedSession) -> AgentSessionOut:
    conv = row.conversation
    return AgentSessionOut(
        session_id=row.session_id,
        title=row.title,
        cwd=row.cwd,
        created_at=row.created_at,
        last_activity_at=row.last_activity_at,
        conversation_id=conv.conversation_id if conv is not None else None,
        running=conv.running if conv is not None else False,
        channel_binding=_binding(conv.channel) if conv is not None else None,
    )


def _listed_row(row: ListedSession) -> AgentSessionRowOut:
    return AgentSessionRowOut(agent_key=row.agent_key, **_session_out(row).model_dump())


@all_router.get("", response_model=AllAgentSessionsResponse)
async def list_all_agent_sessions(
    limit: int = Query(50, ge=1, le=200),
    cursor: str | None = Query(
        None,
        description=(
            "The previous page's next_cursor. Bound to the filters it was issued "
            "for; any other value is 400 CURSOR_INVALID."
        ),
    ),
    q: str | None = Query(
        None,
        max_length=200,
        description="Title or working directory contains this text.",
    ),
    source: str | None = Query(
        None,
        max_length=2000,
        description=(
            "Comma-separated channel uids. Absent is every channel conversation; "
            "local sessions are not listed."
        ),
    ),
    agent: str | None = Query(
        None,
        max_length=2000,
        description="Comma-separated agent keys (e.g. `claude_code,codex`). Absent is every agent.",
    ),
    svc: AgentSessionsListing = Depends(get_agent_sessions_listing),  # noqa: B008
) -> AllAgentSessionsResponse:
    """Every channel conversation, newest activity first, paged by one opaque cursor."""
    page = await svc.list(limit=limit, cursor=cursor, q=q, source=source, agent=agent)
    return AllAgentSessionsResponse(
        sessions=[_listed_row(r) for r in page.items],
        next_cursor=page.next_cursor,
    )


@router.get("/{uid}/sessions", response_model=AgentSessionListResponse)
async def list_agent_sessions(
    uid: str,
    q: str | None = Query(None, description="Case-insensitive search over title and directory."),
    limit: int = Query(50, ge=1, le=200),
    cursor: str | None = Query(
        None,
        description=(
            "The previous page's next_cursor. Bound to the agent and search it was "
            "issued with; any other value is 400 CURSOR_INVALID."
        ),
    ),
    listing: AgentSessionsListing = Depends(get_agent_sessions_listing),  # noqa: B008
    agent_svc: Any = Depends(get_agent_service),  # noqa: B008
) -> AgentSessionListResponse:
    """The agent's channel conversations, most recent activity first."""
    agent = await agent_svc.get(uid)
    agent_key = AgentConfig.model_validate(agent.config).type.value
    page = await listing.list(limit=limit, cursor=cursor, q=q, agent=agent_key)
    return AgentSessionListResponse(
        sessions=[_session_out(r) for r in page.items],
        next_cursor=page.next_cursor,
        total=None,
    )


@router.patch(
    "/{uid}/sessions/{session_id}",
    status_code=status.HTTP_204_NO_CONTENT,
    response_class=Response,
)
async def rename_agent_session(
    uid: str,
    session_id: str,
    body: AgentSessionRename,
    svc: NativeSessionService = Depends(get_native_session_service),  # noqa: B008
) -> None:
    """Rename the session in the agent's own store."""
    await svc.rename(uid, session_id, body.title)


@router.delete(
    "/{uid}/sessions/{session_id}",
    status_code=status.HTTP_204_NO_CONTENT,
    response_class=Response,
)
async def delete_agent_session(
    uid: str,
    session_id: str,
    svc: NativeSessionService = Depends(get_native_session_service),  # noqa: B008
) -> None:
    """Delete the session from the agent's own store (permanent)."""
    await svc.delete(uid, session_id)
