"""``NativeSessionService``: per-type dispatch and the conversation join.

Fake sources stand in for the Agent SDK and the Codex app-server; the agent
lookup is a dict. Covers rename retitling, delete forgetting, a refusal changing
nothing there, and the error cases.
"""

from __future__ import annotations

import pathlib
from datetime import UTC, datetime

import pytest

from coffer.application.agent.native_session_service import NativeSessionService
from coffer.domain.agent.native_sessions import (
    NativeSessionInvalid,
    NativeSessionNotFound,
    UnsupportedAgentType,
)
from coffer.domain.agent.types import AgentType
from coffer.domain.errors import ResourceNotFound
from coffer.domain.resource import Resource

_NOW = datetime(2026, 1, 1, tzinfo=UTC)


def _agent(uid: str, agent_type: str, config_dir: str) -> Resource:
    return Resource(
        uid=uid,
        kind="agent",
        name=agent_type.replace("_", "-"),
        description=None,
        config={"type": agent_type, "config_dir": config_dir},
        enabled=True,
        created_at=_NOW,
        updated_at=_NOW,
    )


class _Agents:
    def __init__(self, *agents: Resource) -> None:
        self._by_uid = {a.uid: a for a in agents}

    async def get(self, uid: str) -> Resource:
        try:
            return self._by_uid[uid]
        except KeyError:
            raise ResourceNotFound(uid) from None


class _Source:
    def __init__(self) -> None:
        self.changes: list[tuple[str, str, str | None]] = []
        self.refuse: Exception | None = None

    async def rename(self, config_dir: pathlib.Path, session_id: str, title: str) -> None:
        if self.refuse is not None:
            raise self.refuse
        self.changes.append(("rename", session_id, title))

    async def delete(self, config_dir: pathlib.Path, session_id: str) -> None:
        if self.refuse is not None:
            raise self.refuse
        self.changes.append(("delete", session_id, None))


class _Conversations:
    def __init__(self) -> None:
        self.calls: list[tuple[str, str, str | None]] = []

    async def retitle(self, session_id: str, title: str) -> None:
        self.calls.append(("retitle", session_id, title))

    async def forget(self, session_id: str) -> None:
        self.calls.append(("forget", session_id, None))


@pytest.fixture
def parts() -> tuple[NativeSessionService, _Source, _Source, _Conversations]:
    claude = _Source()
    codex = _Source()
    conversations = _Conversations()
    service = NativeSessionService(
        agent_service=_Agents(
            _agent("u-claude", "claude_code", "/home/.claude"),
            _agent("u-codex", "codex", "/home/.codex"),
        ),
        sources={AgentType.CLAUDE_CODE: claude, AgentType.CODEX: codex},
        conversations=conversations,
    )
    return service, claude, codex, conversations


@pytest.mark.acceptance(spec="agent-registry", scenario="rename a native session")
async def test_rename_goes_to_the_source_and_retitles_the_conversation(
    parts: tuple[NativeSessionService, _Source, _Source, _Conversations],
) -> None:
    service, claude, _codex, conversations = parts

    await service.rename("u-claude", "s1", "  Better title ")

    assert claude.changes == [("rename", "s1", "Better title")]
    assert conversations.calls == [("retitle", "s1", "Better title")]


@pytest.mark.acceptance(spec="agent-registry", scenario="delete a native session permanently")
async def test_delete_goes_to_the_source_and_forgets_the_conversation(
    parts: tuple[NativeSessionService, _Source, _Source, _Conversations],
) -> None:
    service, claude, _codex, conversations = parts

    await service.delete("u-claude", "s1")

    assert claude.changes == [("delete", "s1", None)]
    assert conversations.calls == [("forget", "s1", None)]


@pytest.mark.acceptance(spec="agent-registry", scenario="an unknown session is not found")
async def test_an_unknown_session_changes_nothing(
    parts: tuple[NativeSessionService, _Source, _Source, _Conversations],
) -> None:
    service, claude, _codex, conversations = parts
    claude.refuse = NativeSessionNotFound("nope")

    with pytest.raises(NativeSessionNotFound):
        await service.delete("u-claude", "nope")
    with pytest.raises(NativeSessionNotFound):
        await service.rename("u-claude", "nope", "Title")

    assert claude.changes == [] and conversations.calls == []


@pytest.mark.acceptance(
    spec="agent-registry", scenario="a refused operation changes nothing in Coffer"
)
async def test_a_refusal_leaves_the_conversation_alone(
    parts: tuple[NativeSessionService, _Source, _Source, _Conversations],
) -> None:
    service, claude, _codex, conversations = parts
    claude.refuse = NativeSessionInvalid("the agent says no")

    with pytest.raises(NativeSessionInvalid, match="the agent says no"):
        await service.delete("u-claude", "s1")
    with pytest.raises(NativeSessionInvalid, match="the agent says no"):
        await service.rename("u-claude", "s1", "Title")

    assert conversations.calls == []


async def test_unknown_agent_and_unsupported_type(
    parts: tuple[NativeSessionService, _Source, _Source, _Conversations],
) -> None:
    service, *_ = parts
    with pytest.raises(ResourceNotFound):
        await service.rename("nope", "s1", "Title")
    claude_only = NativeSessionService(
        agent_service=_Agents(_agent("u-codex", "codex", "/home/.codex")),
        sources={AgentType.CLAUDE_CODE: _Source()},
    )
    with pytest.raises(UnsupportedAgentType):
        await claude_only.rename("u-codex", "s1", "Title")


async def test_a_bad_id_or_title_reaches_no_source(
    parts: tuple[NativeSessionService, _Source, _Source, _Conversations],
) -> None:
    service, claude, _codex, conversations = parts

    for bad in ("../etc", "a b", "", "x" * 129, "id;rm"):
        with pytest.raises(NativeSessionInvalid):
            await service.delete("u-claude", bad)
    with pytest.raises(NativeSessionInvalid):
        await service.rename("u-claude", "abc", "   ")

    assert claude.changes == [] and conversations.calls == []
