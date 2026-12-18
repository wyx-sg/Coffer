"""HTTP coverage for GET /api/v1/agent-sessions — every channel conversation in one list.

Boots the real app with a Claude Code and a Codex agent registered and drives
the route over the conversation index: the listing, its filters, cursor binding
and the conversation with no session yet all run for real.
"""

from __future__ import annotations

import pathlib
from collections.abc import Iterator
from datetime import UTC, datetime
from typing import Any

import pytest
from starlette.testclient import TestClient

from coffer.domain.chat.agent_config import AgentConfig
from coffer.surfaces.http.app import create_app
from coffer.surfaces.http.auth import set_active_token
from coffer.surfaces.http.chat.dependencies import get_chat_service

TOKEN = "test-token-all-agent-sessions"
SID_LINKED = "550e8400-e29b-41d4-a716-446655440000"
URL = "/api/v1/agent-sessions"


def _at(hour: int) -> datetime:
    return datetime(2026, 9, 1, hour, tzinfo=UTC)


@pytest.fixture
def client(tmp_path: pathlib.Path, monkeypatch: pytest.MonkeyPatch) -> Iterator[TestClient]:
    monkeypatch.setenv("HOME", str(tmp_path))
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    monkeypatch.setenv("COFFER_DB_URL", f"sqlite+aiosqlite:///{tmp_path / 'c.db'}")
    monkeypatch.setenv("COFFER_PORT_RANGE_START", "61920")
    monkeypatch.setenv("COFFER_PORT_RANGE_END", "61929")
    set_active_token(TOKEN)
    with TestClient(create_app(), headers={"X-Coffer-Token": TOKEN}) as c:
        for agent_type in ("claude_code", "codex"):
            config_dir = tmp_path / f".{agent_type}"
            config_dir.mkdir()
            r = c.post(
                "/api/v1/agents",
                json={"type": agent_type, "name": agent_type, "config_dir": str(config_dir)},
            )
            assert r.status_code == 201, r.text
        yield c


def _conversation(
    c: TestClient,
    *,
    agent_key: str = "claude_code",
    channel_uid: str = "chan-1",
    session_id: str | None = SID_LINKED,
    title: str = "From the channel",
    cwd: str = "/work",
    at: datetime | None = None,
) -> str:
    chat = get_chat_service()

    async def make() -> str:
        conv = await chat.create_conversation(
            agent_key=agent_key, channel_uid=channel_uid, peer_chat_id="chat-9"
        )
        await chat.rename_conversation(conv.id, new_title=title)
        if session_id is not None:
            await chat.set_agent_config(conv.id, AgentConfig(cwd=cwd, session_id=session_id))
        if at is not None:
            await chat._conversations.touch(conv.id, at)
        return conv.id

    return c.portal.call(make)  # type: ignore[union-attr]


def _ids(body: dict[str, Any]) -> list[str | None]:
    return [s["session_id"] for s in body["sessions"]]


@pytest.mark.acceptance(
    spec="agent-registry", scenario="sessions from two agents are listed in one order"
)
def test_two_agents_are_merged_newest_first_and_paged_by_one_cursor(client: TestClient) -> None:
    _conversation(
        client, agent_key="claude_code", channel_uid="chan-1", session_id="c10", at=_at(10)
    )
    _conversation(client, agent_key="codex", channel_uid="chan-2", session_id="x9", at=_at(9))
    _conversation(client, agent_key="claude_code", channel_uid="chan-1", session_id="c8", at=_at(8))

    first = client.get(URL, params={"limit": 2}).json()
    assert _ids(first) == ["c10", "x9"]
    assert [s["agent_key"] for s in first["sessions"]] == ["claude_code", "codex"]
    assert first["next_cursor"] and "total" not in first

    second = client.get(URL, params={"limit": 2, "cursor": first["next_cursor"]}).json()
    assert _ids(second) == ["c8"]
    assert second["next_cursor"] is None and "total" not in second


@pytest.mark.acceptance(spec="agent-registry", scenario="the listing narrows by source and agent")
def test_the_listing_narrows_by_source_and_agent_and_binds_its_cursor(client: TestClient) -> None:
    _conversation(
        client,
        agent_key="claude_code",
        channel_uid="chan-1",
        session_id=SID_LINKED,
        title="Alpha",
        cwd="/work/alpha",
        at=_at(10),
    )
    _conversation(
        client,
        agent_key="codex",
        channel_uid="chan-2",
        session_id="x9",
        title="Beta",
        cwd="/work/beta",
        at=_at(9),
    )
    _conversation(
        client,
        agent_key="claude_code",
        channel_uid="chan-1",
        session_id="c7",
        title="Gamma",
        cwd="/work/gamma",
        at=_at(7),
    )

    channel = client.get(URL, params={"source": "chan-1"}).json()
    assert _ids(channel) == [SID_LINKED, "c7"]
    assert channel["sessions"][0]["channel_binding"]["channel_uid"] == "chan-1"
    assert _ids(client.get(URL, params={"agent": "codex"}).json()) == ["x9"]
    assert _ids(client.get(URL, params={"agent": "codex", "source": "chan-2"}).json()) == ["x9"]
    assert _ids(client.get(URL, params={"q": "alpha"}).json()) == [SID_LINKED]
    # Local sessions are not a source any more.
    assert _ids(client.get(URL, params={"source": "local"}).json()) == []

    paged = client.get(URL, params={"source": "chan-1", "limit": 1}).json()
    assert paged["next_cursor"]
    for other in ({"source": "chan-2"}, {"source": "chan-1", "agent": "codex"}, {"q": "alpha"}):
        bad = client.get(URL, params={**other, "cursor": paged["next_cursor"]})
        assert bad.status_code == 400
        assert bad.json()["error"]["code"] == "CURSOR_INVALID"
    ok = client.get(URL, params={"source": "chan-1", "limit": 1, "cursor": paged["next_cursor"]})
    assert ok.status_code == 200


@pytest.mark.acceptance(
    spec="agent-registry",
    scenario="a channel conversation with no session yet is listed under its channel",
)
def test_a_channel_conversation_without_a_session_is_listed_under_its_channel(
    client: TestClient,
) -> None:
    conv_id = _conversation(client, channel_uid="chan-2", session_id=None)

    body = client.get(URL, params={"source": "chan-2"}).json()

    assert len(body["sessions"]) == 1
    row = body["sessions"][0]
    assert row["session_id"] is None and row["conversation_id"] == conv_id
    assert row["title"] == "From the channel" and row["agent_key"] == "claude_code"
    assert row["channel_binding"]["channel_uid"] == "chan-2"
    assert body["next_cursor"] is None and "total" not in body
