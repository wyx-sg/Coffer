"""Integration tests for MCP invocation log query route."""

from __future__ import annotations

import json
from contextlib import suppress
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import Any

import pytest
from fastapi import FastAPI
from httpx import ASGITransport, AsyncClient

from coffer.application.audit_service import AuditService
from coffer.application.resource_service import ResourceService
from coffer.domain.activity_content import capture_parts
from coffer.domain.mcp.capability import (
    MCPInvocation,
)
from coffer.domain.mcp.server_config import MCPServerConfig
from coffer.domain.resource import Kind
from coffer.infrastructure.mcp.persistence import MCPInvocationRepo
from coffer.infrastructure.persistence.base import Base
from coffer.infrastructure.persistence.engine import (
    create_async_engine_with_pragmas,
    session_maker,
)
from coffer.infrastructure.persistence.repos import SqlAlchemyAuditRepo
from coffer.surfaces.http import errors as err_handlers
from coffer.surfaces.http.auth import set_active_token
from coffer.surfaces.http.dependencies import get_resource_service
from coffer.surfaces.http.mcp.dependencies import get_invocation_repo
from coffer.surfaces.http.mcp.invocation_routes import router as invocation_router
from tests.support.vault_stores import make_resource_repo

#: The uid of a server since deleted: its rows stay in the log, under the uid.
_GONE_UID = "0123456789abcdef0123456789abcdef"
_STDIO = {"transport": {"type": "stdio", "command": "/bin/true", "args": []}}


def _make_invocation(
    resource_uid: str,
    capability_key: str = "read_file",
    status: str = "ok",
    duration_ms: int = 10,
    offset_seconds: int = 0,
    session_id: str | None = None,
    agent_uid: str | None = None,
    content: dict[str, Any] | None = None,
) -> MCPInvocation:
    return MCPInvocation(
        id=None,
        timestamp=datetime.now(tz=UTC) - timedelta(seconds=offset_seconds),
        resource_uid=resource_uid,
        capability_type="tool",
        capability_key=capability_key,
        duration_ms=duration_ms,
        status=status,  # type: ignore[arg-type]
        error_message="boom" if status == "error" else None,
        session_id=session_id,
        agent_uid=agent_uid,
        content=content,
    )


async def _build_app(
    tmp_path: Path,
) -> tuple[FastAPI, Any, MCPInvocationRepo, ResourceService, dict[str, str]]:
    """Build a minimal FastAPI app wired for invocation route tests.

    Registers two real servers because the routes now address by uid and
    resolve the label back at read time — there is nothing for a test to assert
    about ``resource_name`` unless the resources actually exist. ``uids`` maps
    each server's name to its uid, since a uid is minted and cannot be spelled
    by the test.
    """
    engine = create_async_engine_with_pragmas(f"sqlite+aiosqlite:///{tmp_path / 'c.db'}")
    async with engine.begin() as conn:
        await conn.run_sync(Base.metadata.create_all)
    sm = session_maker(engine)

    inv_repo = MCPInvocationRepo(sm)
    rsvc = ResourceService(
        kinds={
            "mcp_server": Kind(
                name="mcp_server",
                display_name="MCP Server",
                config_schema=MCPServerConfig,
            )
        },
        repo=make_resource_repo(),
        audit=AuditService(SqlAlchemyAuditRepo(sm)),
    )
    uids = {
        name: (await rsvc.register(kind="mcp_server", name=name, config=_STDIO, actor="test")).uid
        for name in ("fs", "jira", "other_server")
    }

    set_active_token("test-token")

    app = FastAPI()
    err_handlers.register(app)
    app.include_router(invocation_router)
    app.dependency_overrides[get_invocation_repo] = lambda: inv_repo
    app.dependency_overrides[get_resource_service] = lambda: rsvc

    return app, engine, inv_repo, rsvc, uids


@pytest.fixture
async def inv_client(tmp_path: Path):
    """Yield (client, engine, inv_repo, rsvc, uids)."""
    app, engine, inv_repo, rsvc, uids = await _build_app(tmp_path)
    transport = ASGITransport(app=app)
    async with AsyncClient(
        transport=transport,
        base_url="http://test",
        headers={"X-Coffer-Token": "test-token"},
    ) as client:
        yield client, engine, inv_repo, rsvc, uids

    with suppress(BaseException):
        await engine.dispose()  # type: ignore[union-attr]


# ---------------------------------------------------------------------------
# Empty state
# ---------------------------------------------------------------------------


@pytest.mark.asyncio
async def test_empty_invocations_list(inv_client: tuple) -> None:
    client, _engine, _repo, _rsvc, uids = inv_client
    r = await client.get(f"/api/v1/resources/mcp_server/{uids['fs']}/invocations")
    assert r.status_code == 200, r.text
    assert r.json() == {"invocations": [], "next_cursor": None, "total": 0}


@pytest.mark.asyncio
async def test_per_server_invocations_404_for_unknown_uid(inv_client: tuple) -> None:
    """ "No such server" and "this server has made no calls" are different
    answers, and the resource page needs to tell them apart."""
    client, *_ = inv_client
    r = await client.get("/api/v1/resources/mcp_server/nosuchuid/invocations")
    assert r.status_code == 404, r.text
    assert r.json()["error"]["code"] == "RESOURCE_NOT_FOUND"


@pytest.mark.asyncio
async def test_invocations_requires_auth(tmp_path: Path) -> None:
    app, engine, _repo, _rsvc, uids = await _build_app(tmp_path)
    transport = ASGITransport(app=app)
    try:
        async with AsyncClient(
            transport=transport,
            base_url="http://test",
            headers={"X-Coffer-Token": "bad-token"},
        ) as client:
            r = await client.get(f"/api/v1/resources/mcp_server/{uids['fs']}/invocations")
            assert r.status_code == 401
    finally:
        await engine.dispose()


# ---------------------------------------------------------------------------
# Basic retrieval
# ---------------------------------------------------------------------------


@pytest.mark.asyncio
async def test_invocations_returned_after_insert(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    await repo.insert(_make_invocation(uids["fs"]))
    await repo.insert(_make_invocation(uids["fs"], capability_key="write_file"))

    r = await client.get(f"/api/v1/resources/mcp_server/{uids['fs']}/invocations")
    assert r.status_code == 200
    body = r.json()
    assert len(body["invocations"]) == 2
    keys = {inv["capability_key"] for inv in body["invocations"]}
    assert keys == {"read_file", "write_file"}


@pytest.mark.asyncio
async def test_invocations_scoped_to_one_server(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    await repo.insert(_make_invocation(uids["fs"]))
    await repo.insert(_make_invocation(uids["other_server"]))

    r = await client.get(f"/api/v1/resources/mcp_server/{uids['fs']}/invocations")
    assert r.status_code == 200
    body = r.json()
    assert len(body["invocations"]) == 1
    assert body["invocations"][0]["capability_key"] == "read_file"


# ---------------------------------------------------------------------------
# Status filter
# ---------------------------------------------------------------------------


@pytest.mark.asyncio
async def test_filter_by_status_ok(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    fs = uids["fs"]
    await repo.insert(_make_invocation(fs, status="ok"))
    await repo.insert(_make_invocation(fs, capability_key="write_file", status="error"))
    await repo.insert(_make_invocation(fs, capability_key="other", status="timeout"))

    r = await client.get(f"/api/v1/resources/mcp_server/{fs}/invocations?status=ok")
    assert r.status_code == 200
    body = r.json()
    assert len(body["invocations"]) == 1
    assert body["invocations"][0]["status"] == "ok"


@pytest.mark.asyncio
async def test_filter_by_status_error(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    fs = uids["fs"]
    await repo.insert(_make_invocation(fs, status="ok"))
    await repo.insert(_make_invocation(fs, capability_key="write_file", status="error"))

    r = await client.get(f"/api/v1/resources/mcp_server/{fs}/invocations?status=error")
    assert r.status_code == 200
    body = r.json()
    assert len(body["invocations"]) == 1
    assert body["invocations"][0]["status"] == "error"
    assert body["invocations"][0]["error_message"] == "boom"


# ---------------------------------------------------------------------------
# Limit filter
# ---------------------------------------------------------------------------


@pytest.mark.asyncio
async def test_limit_filter(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    for i in range(10):
        await repo.insert(_make_invocation(uids["fs"], capability_key=f"tool_{i}"))

    r = await client.get(f"/api/v1/resources/mcp_server/{uids['fs']}/invocations?limit=3")
    assert r.status_code == 200
    assert len(r.json()["invocations"]) == 3


@pytest.mark.asyncio
async def test_limit_min_boundary(inv_client: tuple) -> None:
    client, _engine, _repo, _rsvc, uids = inv_client
    r = await client.get(f"/api/v1/resources/mcp_server/{uids['fs']}/invocations?limit=0")
    # limit must be ge=1 → FastAPI validation returns 422
    assert r.status_code == 422


@pytest.mark.asyncio
async def test_limit_max_boundary(inv_client: tuple) -> None:
    client, _engine, _repo, _rsvc, uids = inv_client
    r = await client.get(f"/api/v1/resources/mcp_server/{uids['fs']}/invocations?limit=501")
    assert r.status_code == 422


# ---------------------------------------------------------------------------
# Since filter
# ---------------------------------------------------------------------------


@pytest.mark.asyncio
async def test_since_filter(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    fs = uids["fs"]
    # Insert one old and one recent invocation
    await repo.insert(_make_invocation(fs, capability_key="old_tool", offset_seconds=3600))
    await repo.insert(_make_invocation(fs, capability_key="recent_tool", offset_seconds=10))

    # Use UTC Z suffix which FastAPI / Python datetime parsing accepts without
    # needing to URL-encode the '+' in '+00:00'.
    cutoff = (datetime.now(tz=UTC) - timedelta(seconds=60)).strftime("%Y-%m-%dT%H:%M:%SZ")
    r = await client.get(f"/api/v1/resources/mcp_server/{fs}/invocations?since={cutoff}")
    assert r.status_code == 200
    body = r.json()
    assert len(body["invocations"]) == 1
    assert body["invocations"][0]["capability_key"] == "recent_tool"


# ---------------------------------------------------------------------------
# Response shape
# ---------------------------------------------------------------------------


@pytest.mark.asyncio
async def test_invocation_response_shape(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    await repo.insert(
        _make_invocation(uids["fs"], capability_key="read_file", session_id="sess-123")
    )
    r = await client.get(f"/api/v1/resources/mcp_server/{uids['fs']}/invocations")
    assert r.status_code == 200
    inv = r.json()["invocations"][0]
    assert "timestamp" in inv
    assert inv["capability_type"] == "tool"
    assert inv["capability_key"] == "read_file"
    assert isinstance(inv["duration_ms"], int)
    assert inv["status"] == "ok"
    assert inv["session_id"] == "sess-123"
    assert inv["error_message"] is None
    # The row id is the log's own, and a session that reported no agent names none.
    [stored] = await repo.query(resource_uid=uids["fs"])
    assert inv["id"] == stored.id
    assert inv["agent_uid"] is None


@pytest.mark.acceptance(
    spec="mcp-gateway", scenario="invocation log records a call's arguments and result"
)
@pytest.mark.asyncio
async def test_a_list_carries_no_content_and_the_row_records_it(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    content = capture_parts(
        {"arguments": {"query": "coffer"}, "result": {"content": [{"type": "text", "text": "ok"}]}}
    )
    await repo.insert(_make_invocation(uids["fs"], capability_key="search", content=content))

    listed = (await client.get(f"/api/v1/resources/mcp_server/{uids['fs']}/invocations")).json()
    inv = listed["invocations"][0]
    assert "content" not in inv
    assert inv["capability_key"] == "search" and inv["resource_name"] == "fs"
    stored = await repo.get(inv["id"])
    assert stored is not None and stored.content is not None
    assert json.loads(stored.content["arguments"]["text"]) == {"query": "coffer"}
    assert json.loads(stored.content["result"]["text"])["content"][0]["text"] == "ok"


@pytest.mark.asyncio
async def test_per_server_route_carries_resource_name(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    await repo.insert(_make_invocation(uids["fs"]))

    r = await client.get(f"/api/v1/resources/mcp_server/{uids['fs']}/invocations")
    [inv] = r.json()["invocations"]
    assert inv["resource_uid"] == uids["fs"]
    assert inv["resource_name"] == "fs"


# ---------------------------------------------------------------------------
# Read-time name resolution (ADR identity-is-the-uid-inside-the-file)
# ---------------------------------------------------------------------------


@pytest.mark.asyncio
async def test_rename_carries_the_whole_history_under_the_new_name(inv_client: tuple) -> None:
    """The log is keyed by identity, so a rename leaves one history one
    history — and, because the label is resolved at read time rather than
    stored, every past row reads under the CURRENT name. That is the trade the
    contract spells out, so pin it: nothing here should read "fs" afterwards.
    """
    client, _engine, repo, rsvc, uids = inv_client
    await repo.insert(_make_invocation(uids["fs"], capability_key="before_rename"))
    await rsvc.rename(uids["fs"], "filesystem", actor="test")
    await repo.insert(_make_invocation(uids["fs"], capability_key="after_rename"))

    r = await client.get(f"/api/v1/resources/mcp_server/{uids['fs']}/invocations")
    body = r.json()["invocations"]
    assert {inv["capability_key"] for inv in body} == {"before_rename", "after_rename"}
    assert {inv["resource_name"] for inv in body} == {"filesystem"}


@pytest.mark.asyncio
async def test_name_resolution_is_one_lookup_for_the_whole_page(
    inv_client: tuple,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """A page of rows costs ONE resource query, not one per row."""
    client, _engine, repo, rsvc, uids = inv_client
    for i in range(12):
        await repo.insert(_make_invocation(uids["fs"], capability_key=f"tool_{i}"))

    calls: list[Any] = []
    real_list = rsvc.list

    async def _counting_list(*args: Any, **kwargs: Any) -> Any:
        calls.append(kwargs)
        return await real_list(*args, **kwargs)

    monkeypatch.setattr(rsvc, "list", _counting_list)

    r = await client.get(f"/api/v1/resources/mcp_server/{uids['fs']}/invocations")
    assert len(r.json()["invocations"]) == 12
    assert len(calls) == 1, f"expected one resource lookup for the page, got {len(calls)}"


# ---------------------------------------------------------------------------
# Calling agent (spec mcp-gateway "Record invocations with redacted, bounded content")
# ---------------------------------------------------------------------------


@pytest.mark.asyncio
async def test_agent_uid_is_carried_and_filters_the_server_route(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    fs = uids["fs"]
    await repo.insert(_make_invocation(fs, capability_key="mine", agent_uid="agent-a"))
    await repo.insert(_make_invocation(fs, capability_key="theirs", agent_uid="agent-b"))
    await repo.insert(_make_invocation(fs, capability_key="nobody"))

    per_server = await client.get(
        f"/api/v1/resources/mcp_server/{fs}/invocations?agent_uid=agent-a"
    )
    assert [inv["capability_key"] for inv in per_server.json()["invocations"]] == ["mine"]
    assert per_server.json()["invocations"][0]["agent_uid"] == "agent-a"
    assert per_server.json()["total"] == 1


@pytest.mark.asyncio
async def test_a_cursor_is_bound_to_the_agent_filter(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    fs = uids["fs"]
    for i in range(3):
        await repo.insert(
            _make_invocation(fs, capability_key=f"t{i}", offset_seconds=i, agent_uid="a")
        )

    base = f"/api/v1/resources/mcp_server/{fs}/invocations"
    issued = (await client.get(base, params={"limit": 1})).json()["next_cursor"]
    assert issued is not None
    refused = await client.get(base, params={"limit": 1, "agent_uid": "a", "cursor": issued})
    assert refused.status_code == 400, refused.text
    assert refused.json()["error"]["code"] == "CURSOR_INVALID"

    bound = (await client.get(base, params={"limit": 1, "agent_uid": "a"})).json()
    follow = await client.get(
        base, params={"limit": 1, "agent_uid": "a", "cursor": bound["next_cursor"]}
    )
    assert follow.status_code == 200, follow.text
    assert [inv["capability_key"] for inv in follow.json()["invocations"]] == ["t1"]


# ---------------------------------------------------------------------------
# Total (spec resource-framework "Count a log's matching rows beside each page")
# ---------------------------------------------------------------------------


@pytest.mark.acceptance(
    spec="resource-framework", scenario="a malformed or foreign cursor is refused"
)
@pytest.mark.asyncio
async def test_a_malformed_or_foreign_cursor_is_refused(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    fs = uids["fs"]
    await repo.insert(_make_invocation(fs, capability_key="ok-1", status="ok"))
    await repo.insert(_make_invocation(fs, capability_key="ok-2", status="ok"))
    await repo.insert(_make_invocation(fs, capability_key="err-1", status="error"))

    base = f"/api/v1/resources/mcp_server/{fs}/invocations"
    issued = (await client.get(base, params={"status": "ok", "limit": 1})).json()["next_cursor"]
    assert issued is not None
    foreign = await client.get(base, params={"status": "error", "cursor": issued})
    assert foreign.status_code == 400, foreign.text
    assert foreign.json()["error"]["code"] == "CURSOR_INVALID"
    malformed = await client.get(base, params={"cursor": "not-a-cursor"})
    assert malformed.status_code == 400, malformed.text
    assert malformed.json()["error"]["code"] == "CURSOR_INVALID"


@pytest.mark.acceptance(
    spec="resource-framework",
    scenario="a page read after new rows arrive neither repeats nor skips",
)
@pytest.mark.asyncio
async def test_a_page_read_after_new_rows_arrive_neither_repeats_nor_skips(
    inv_client: tuple,
) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    fs = uids["fs"]
    for i in range(5):
        await repo.insert(
            _make_invocation(fs, capability_key=f"original-{i}", offset_seconds=100 + i * 10)
        )

    base = f"/api/v1/resources/mcp_server/{fs}/invocations"
    first = (await client.get(base, params={"limit": 2})).json()
    assert [inv["capability_key"] for inv in first["invocations"]] == [
        "original-0",
        "original-1",
    ]
    assert first["next_cursor"] is not None

    await repo.insert(_make_invocation(fs, capability_key="new", offset_seconds=0))
    second = (await client.get(base, params={"limit": 2, "cursor": first["next_cursor"]})).json()
    third = (await client.get(base, params={"limit": 2, "cursor": second["next_cursor"]})).json()
    assert [inv["capability_key"] for inv in second["invocations"]] == [
        "original-2",
        "original-3",
    ]
    assert [inv["capability_key"] for inv in third["invocations"]] == ["original-4"]
    assert third["next_cursor"] is None
    read = [inv["capability_key"] for page in (first, second, third) for inv in page["invocations"]]
    assert read == [f"original-{i}" for i in range(5)]
    assert "new" not in read


@pytest.mark.acceptance(spec="resource-framework", scenario="the last page carries no next cursor")
@pytest.mark.asyncio
async def test_the_last_page_carries_no_next_cursor(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    fs = uids["fs"]
    for i in range(3):
        await repo.insert(_make_invocation(fs, capability_key=f"row-{i}", offset_seconds=i))

    body = (
        await client.get(f"/api/v1/resources/mcp_server/{fs}/invocations", params={"limit": 3})
    ).json()
    assert len(body["invocations"]) == 3
    assert body["next_cursor"] is None


@pytest.mark.acceptance(
    spec="resource-framework", scenario="a page carries the count of every matching row"
)
@pytest.mark.asyncio
async def test_total_counts_every_matching_row_on_every_page(inv_client: tuple) -> None:
    client, _engine, repo, _rsvc, uids = inv_client
    fs = uids["fs"]
    for i in range(3):
        await repo.insert(
            _make_invocation(fs, capability_key=f"err{i}", status="error", offset_seconds=i)
        )
    await repo.insert(_make_invocation(fs, capability_key="fine-1", status="ok"))
    await repo.insert(_make_invocation(fs, capability_key="fine-2", status="ok"))

    base = f"/api/v1/resources/mcp_server/{fs}/invocations"
    first = (await client.get(base, params={"status": "error", "limit": 2})).json()
    assert len(first["invocations"]) == 2
    assert first["total"] == 3
    second = (
        await client.get(
            base,
            params={"status": "error", "limit": 2, "cursor": first["next_cursor"]},
        )
    ).json()
    assert len(second["invocations"]) == 1
    assert second["total"] == 3


# ---------------------------------------------------------------------------
# Hand-off for a call the server never answered
# ---------------------------------------------------------------------------
