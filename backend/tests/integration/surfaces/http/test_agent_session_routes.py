"""HTTP coverage for /api/v1/agents/{uid}/sessions.

Boots the real app and registers a Claude Code and a Codex agent. The channel
conversation index is the one listing; rename and delete still go to the agent's
own store for a conversation that has a native session.
"""

from __future__ import annotations

import pathlib
from collections.abc import Iterator

import claude_agent_sdk
import pytest
from starlette.testclient import TestClient

from coffer.application.chat import turn_state
from coffer.domain.chat.agent_config import AgentConfig
from coffer.surfaces.http.app import create_app
from coffer.surfaces.http.auth import set_active_token
from coffer.surfaces.http.chat.dependencies import get_chat_service

TOKEN = "test-token-agent-sessions"
SID = "550e8400-e29b-41d4-a716-446655440000"


@pytest.fixture
def client(tmp_path: pathlib.Path, monkeypatch: pytest.MonkeyPatch) -> Iterator[TestClient]:
    monkeypatch.setenv("HOME", str(tmp_path))
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    monkeypatch.setenv("COFFER_DB_URL", f"sqlite+aiosqlite:///{tmp_path / 'c.db'}")
    monkeypatch.setenv("COFFER_PORT_RANGE_START", "61900")
    monkeypatch.setenv("COFFER_PORT_RANGE_END", "61909")
    set_active_token(TOKEN)
    with TestClient(create_app(), headers={"X-Coffer-Token": TOKEN}) as c:
        yield c


def _register(c: TestClient, agent_type: str, config_dir: pathlib.Path) -> str:
    config_dir.mkdir(parents=True, exist_ok=True)
    r = c.post(
        "/api/v1/agents",
        json={"type": agent_type, "name": agent_type, "config_dir": str(config_dir)},
    )
    assert r.status_code == 201, r.text
    return r.json()["uid"]


def _conversation(
    c: TestClient,
    session_id: str | None,
    *,
    title: str = "Chat",
    agent_key: str = "claude_code",
    cwd: str = "/work/repo",
) -> str:
    chat = get_chat_service()

    async def make() -> str:
        conv = await chat.create_conversation(
            agent_key=agent_key, channel_uid="chan-1", peer_chat_id="chat-9"
        )
        await chat.rename_conversation(conv.id, new_title=title)
        if session_id is not None:
            await chat.set_agent_config(conv.id, AgentConfig(cwd=cwd, session_id=session_id))
        return conv.id

    return c.portal.call(make)  # type: ignore[union-attr]


def _conversation_ids(c: TestClient) -> list[str]:
    r = c.get("/api/v1/agent-sessions", params={"source": "chan-1"})
    assert r.status_code == 200, r.text
    return [x["conversation_id"] for x in r.json()["sessions"]]


@pytest.mark.acceptance(
    spec="agent-registry", scenario="browse an agent's channel conversations with title and search"
)
def test_list_searches_pages_and_audits_nothing(client: TestClient, tmp_path: pathlib.Path) -> None:
    uid = _register(client, "claude_code", tmp_path / ".claude")
    for i in range(5):
        _conversation(client, f"s{i}", title=f"task s{i}", cwd=f"/work/p{i % 2}")

    first = client.get(f"/api/v1/agents/{uid}/sessions", params={"limit": 2})
    assert first.status_code == 200, first.text
    body = first.json()
    assert len(body["sessions"]) == 2
    assert body["sessions"][0]["conversation_id"] is not None
    assert body["sessions"][0]["channel_binding"]["channel_uid"] == "chan-1"
    assert body["total"] is None and body["next_cursor"]

    second = client.get(
        f"/api/v1/agents/{uid}/sessions", params={"limit": 2, "cursor": body["next_cursor"]}
    )
    assert second.status_code == 200
    assert len(second.json()["sessions"]) == 2

    # Search matches the working directory too, and addresses the agent by type.
    found = client.get("/api/v1/agents/claude-code/sessions", params={"q": "P1"})
    assert found.status_code == 200
    assert found.json()["sessions"]
    assert all("p1" in (s["cwd"] or "") for s in found.json()["sessions"])

    # A cursor issued for one search is refused for another.
    stale = client.get(
        f"/api/v1/agents/{uid}/sessions",
        params={"q": "p1", "cursor": body["next_cursor"]},
    )
    assert stale.status_code == 400 and stale.json()["error"]["code"] == "CURSOR_INVALID"


@pytest.mark.acceptance(spec="agent-registry", scenario="rename a native session")
def test_rename_changes_the_agents_store_and_the_conversations_title(
    client: TestClient, tmp_path: pathlib.Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    calls: list[tuple[str, ...]] = []
    monkeypatch.setattr(
        claude_agent_sdk, "rename_session", lambda sid, title: calls.append((sid, title))
    )
    uid = _register(client, "claude_code", tmp_path / ".claude")
    conv_id = _conversation(client, SID)

    renamed = client.patch(f"/api/v1/agents/{uid}/sessions/{SID}", json={"title": "Better"})

    assert renamed.status_code == 204
    assert calls == [(SID, "Better")]
    assert client.get(f"/api/v1/chat/conversations/{conv_id}").json()["title"] == "Better"


@pytest.mark.acceptance(spec="agent-registry", scenario="delete a native session permanently")
def test_delete_cancels_the_turn_and_removes_the_conversations_row(
    client: TestClient, tmp_path: pathlib.Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    calls: list[tuple[str, ...]] = []
    monkeypatch.setattr(claude_agent_sdk, "delete_session", lambda sid: calls.append((sid,)))
    uid = _register(client, "claude_code", tmp_path / ".claude")
    conv_id = _conversation(client, SID)
    other = _conversation(client, "another-session")
    turn_state.state_for(conv_id).active = turn_state.ActiveTurn()

    deleted = client.delete(f"/api/v1/agents/{uid}/sessions/{SID}")

    assert deleted.status_code == 204
    assert calls == [(SID,)]
    assert not turn_state.is_running(conv_id)
    assert _conversation_ids(client) == [other]


@pytest.mark.acceptance(
    spec="agent-registry", scenario="a refused operation changes nothing in Coffer"
)
def test_a_refused_delete_keeps_the_conversation(
    client: TestClient, tmp_path: pathlib.Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def refuse(sid: str) -> None:
        raise ValueError("the agent will not delete this one")

    monkeypatch.setattr(claude_agent_sdk, "delete_session", refuse)
    uid = _register(client, "claude_code", tmp_path / ".claude")
    conv_id = _conversation(client, SID)

    refused = client.delete(f"/api/v1/agents/{uid}/sessions/{SID}")

    assert refused.status_code == 400, refused.text
    assert "will not delete" in refused.text
    assert _conversation_ids(client) == [conv_id]


@pytest.mark.acceptance(
    spec="agent-registry",
    scenario="a channel conversation row carries its channel and running state",
)
def test_a_channel_conversation_row_carries_its_channel_and_running_state(
    client: TestClient, tmp_path: pathlib.Path
) -> None:
    uid = _register(client, "claude_code", tmp_path / ".claude")
    conv_id = _conversation(client, SID)
    unstarted = _conversation(client, None)
    turn_state.state_for(conv_id).active = turn_state.ActiveTurn()

    rows = client.get(f"/api/v1/agents/{uid}/sessions").json()["sessions"]
    by_conv = {r["conversation_id"]: r for r in rows}

    linked, fresh = by_conv[conv_id], by_conv[unstarted]
    assert linked["session_id"] == SID
    assert linked["running"] is True
    assert linked["channel_binding"]["channel_uid"] == "chan-1"
    assert linked["channel_binding"]["chat_id"] == "chat-9"
    assert fresh["session_id"] is None and fresh["running"] is False
    assert fresh["channel_binding"]["channel_uid"] == "chan-1"
