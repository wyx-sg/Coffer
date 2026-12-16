"""What each experimental feature closes beyond its routes, through the real daemon.

Spec experimental-features "Close every surface of a switched-off feature" and
"Withdraw what a switched-off feature put in front of agents", on the shipped
features. Boots ``create_app`` under a throwaway HOME with the fixtures of
``test_feature_gates``.
"""

from __future__ import annotations

import pathlib

import pytest

from coffer.infrastructure.daemon import config as daemon_config
from tests.integration.surfaces.http import test_feature_gates as gates
from tests.integration.surfaces.http import test_feature_kind_gates as kind_gates
from tests.support.mcp_wire import INIT_PARAMS

home = gates.home
_client = gates._client
_switch = gates._switch
_assert_disabled = gates._assert_disabled


@pytest.mark.parametrize(
    ("key", "kind"), [("knowledge", "knowledge"), ("scheduled_tasks", "scheduled_task")]
)
def test_a_kind_an_experimental_feature_owns_is_out_of_reach_while_it_is_off(
    home: pathlib.Path, key: str, kind: str
) -> None:
    daemon_config.write_feature_setting(key, False)
    with _client() as c:
        _assert_disabled(c.get("/api/v1/resources", params={"kind": kind}), key)
        # An unfiltered list leaves its rows out; an always-on kind is untouched.
        listed = c.get("/api/v1/resources").json()["resources"]
        assert all(r["kind"] != kind for r in listed)
        assert c.get("/api/v1/resources", params={"kind": "agent"}).status_code == 200
        assert c.get("/api/v1/resources", params={"kind": "skill"}).status_code == 200
        # The provider kind graduated with models: never out of reach.
        assert c.get("/api/v1/resources", params={"kind": "provider"}).status_code == 200
        # Switching on makes the kind reachable again, without a restart.
        _switch(c, key, True)
        assert c.get("/api/v1/resources", params={"kind": kind}).status_code == 200


def _unknown_call(c: object, name: str) -> bool:
    session = gates._mcp(c, None, "initialize", INIT_PARAMS).headers["mcp-session-id"]  # type: ignore[arg-type]
    unknown = gates._mcp(
        c,  # type: ignore[arg-type]
        session,
        "tools/call",
        {"name": "coffer__nosuchtool", "arguments": {}},
    ).json()
    called = gates._mcp(
        c,  # type: ignore[arg-type]
        session,
        "tools/call",
        {"name": name, "arguments": {}},
    ).json()
    return gates._unknown_as(called, unknown, name)


@pytest.mark.acceptance(
    spec="experimental-features",
    scenario="knowledge off adds or removes no built-in tool",
)
@pytest.mark.acceptance(
    spec="experimental-features",
    scenario="knowledge off leaves scheduled tasks and channels working",
)
def test_knowledge_off_hides_the_write_tool(home: pathlib.Path) -> None:
    with _client() as c:
        on_tools = {t for t in kind_gates._listed_tools(c) if t.startswith("coffer__")}
        assert on_tools == {"coffer__search_tools", "coffer__channel_notify"}
        assert "Its knowledge is markdown" in kind_gates._instructions(c)
        # There is no write tool to hide: it is unknown with the feature on, too.
        assert _unknown_call(c, "coffer__write")

        _switch(c, "knowledge", False)
        # Scheduled tasks, channels and conversations carry on.
        assert c.get("/api/v1/scheduled-tasks").status_code == 200
        assert c.get("/api/v1/resources", params={"kind": "channel"}).status_code == 200
        assert c.get("/api/v1/agent-sessions").status_code == 200
        tools = {t for t in kind_gates._listed_tools(c) if t.startswith("coffer__")}
        text = kind_gates._instructions(c)
        assert tools == on_tools
        # The handshake names exactly the tools the list carries and says nothing
        # of knowledge.
        assert kind_gates._named_tools(text) <= tools
        assert "Its knowledge is markdown" not in text
        # A call to the withdrawn tool answers as an unknown tool.
        assert _unknown_call(c, "coffer__write")

        _switch(c, "knowledge", True)
        assert "Its knowledge is markdown" in kind_gates._instructions(c)


@pytest.mark.acceptance(
    spec="experimental-features",
    scenario="scheduled tasks off leaves knowledge and channels working",
)
def test_scheduled_tasks_off_leaves_knowledge_and_channels_working(
    home: pathlib.Path,
) -> None:
    with _client() as c:
        _switch(c, "scheduled_tasks", False)
        # Knowledge, channels and conversations carry on.
        assert c.get("/api/v1/knowledge/collections").status_code == 200
        assert c.get("/api/v1/resources", params={"kind": "channel"}).status_code == 200
        assert c.get("/api/v1/agent-sessions").status_code == 200
        # Knowledge is its own feature and stays in the handshake.
        assert "Its knowledge is markdown" in kind_gates._instructions(c)


@pytest.mark.acceptance(
    spec="experimental-features",
    scenario="knowledge off re-renders the coffer-guide skill without its knowledge sections",
)
def test_knowledge_off_re_renders_the_guide_without_its_knowledge_sections(
    home: pathlib.Path,
) -> None:
    with _client() as c:
        before = kind_gates._guide(home)
        assert "Knowledge is files, and each collection sets its own rules" in before
        assert "Tidying a collection" in before

        _switch(c, "knowledge", False)
        off = kind_gates._guide(home)
        assert "Tidying a collection" not in off
        assert "Knowledge is files, and each collection sets its own rules" not in off
        assert "coffer__search_tools" in off
        assert "<!--" not in off

        _switch(c, "knowledge", True)
        assert kind_gates._guide(home) == before


@pytest.mark.acceptance(
    spec="experimental-features", scenario="scheduled tasks off closes their routes"
)
def test_scheduled_tasks_off_closes_their_routes(home: pathlib.Path) -> None:
    """Spec experimental-features "Close the scheduled tasks feature's
    surfaces": off, the routes answer feature_disabled; on again, they open."""
    daemon_config.write_feature_setting("scheduled_tasks", False)
    with _client() as c:
        _assert_disabled(c.get("/api/v1/scheduled-tasks"), "scheduled_tasks")
        _switch(c, "scheduled_tasks", True)
        assert c.get("/api/v1/scheduled-tasks").status_code == 200
