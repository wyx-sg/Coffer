"""Acceptance coverage, over the real app, for the OpenCode agent type
(spec agent-registry/opencode).

Each test boots ``create_app`` against a temp ``HOME``, registers the agent
through ``POST /api/v1/agents`` and drives the routes the web UI and the CLI
call. Nothing here reads or writes the real home directory.
"""

from __future__ import annotations

import json
import pathlib

import pytest
from starlette.testclient import TestClient

from coffer.surfaces.http.app import create_app
from coffer.surfaces.http.auth import set_active_token
from tests.support.facets import put_programs_on_path

TOKEN = "test-token-new-agent-types"


def _app(tmp_path: pathlib.Path, monkeypatch, port_start: int):
    monkeypatch.setenv("HOME", str(tmp_path))
    monkeypatch.setenv("COFFER_DB_URL", f"sqlite+aiosqlite:///{tmp_path / 'c.db'}")
    monkeypatch.setenv("COFFER_PORT_RANGE_START", str(port_start))
    monkeypatch.setenv("COFFER_PORT_RANGE_END", str(port_start + 9))
    shim = tmp_path / "coffer-mcp-shim"
    shim.write_text("#!/bin/sh\n", encoding="utf-8")
    monkeypatch.setenv("COFFER_MCP_SHIM_PATH", str(shim))
    return create_app()


def _client(app) -> TestClient:
    set_active_token(TOKEN)
    return TestClient(app, headers={"X-Coffer-Token": TOKEN})


def _register(c: TestClient, agent_type: str) -> str:
    r = c.post("/api/v1/agents", json={"type": agent_type})
    assert r.status_code == 201, r.text
    return r.json()["uid"]


def _connect(c: TestClient, uid: str) -> None:
    r = c.post(f"/api/v1/agents/{uid}/coffer-connection")
    assert r.status_code in (200, 204), r.text


def _candidates(c: TestClient) -> dict[str, dict]:
    return {x["type"]: x for x in c.get("/api/v1/agents/candidates").json()["candidates"]}


def _shim(tmp_path: pathlib.Path) -> str:
    return str(tmp_path / "coffer-mcp-shim")


def _write_skill_folder(folder: pathlib.Path, name: str) -> None:
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "SKILL.md").write_text(
        f"---\nname: {name}\ndescription: A test skill named {name}.\n---\n\nbody\n",
        encoding="utf-8",
    )


def _assert_skill_reaches_agents_skills(tmp_path, monkeypatch, agent_type: str, port: int):
    src = tmp_path / "src"
    _write_skill_folder(src, "shared-one")
    app = _app(tmp_path, monkeypatch, port)
    with _client(app) as c:
        _register(c, agent_type)
        r = c.post("/api/v1/skills/import", json={"path": str(src)})
        assert r.status_code == 201, r.text
        link = tmp_path / ".agents" / "skills" / "shared-one"
        assert link.exists()
        assert (link / "SKILL.md").read_text(encoding="utf-8").startswith("---")


# ---------------------------------------------------------------------------
# agent-registry/opencode
# ---------------------------------------------------------------------------


def _opencode_dir(tmp_path: pathlib.Path) -> pathlib.Path:
    d = tmp_path / ".config" / "opencode"
    d.mkdir(parents=True, exist_ok=True)
    return d


@pytest.mark.acceptance(
    spec="agent-registry/opencode", scenario="discover OpenCode by its config directory"
)
def test_opencode_is_found_at_config_opencode(tmp_path, monkeypatch):
    _opencode_dir(tmp_path)
    put_programs_on_path(monkeypatch, tmp_path / "bin", {"opencode": "1.19.6"})
    app = _app(tmp_path, monkeypatch, 61540)
    with _client(app) as c:
        cand = _candidates(c)["opencode"]
        assert cand["config_dir"] == str(tmp_path / ".config" / "opencode")
        assert cand["state"] == "installed_active"


@pytest.mark.acceptance(
    spec="agent-registry/opencode", scenario="install Coffer's MCP into OpenCode's config"
)
def test_opencode_install_writes_a_local_command_array(tmp_path, monkeypatch):
    config = _opencode_dir(tmp_path) / "opencode.json"
    config.write_text(json.dumps({"model": "anthropic/claude-x"}), encoding="utf-8")
    app = _app(tmp_path, monkeypatch, 61560)
    with _client(app) as c:
        uid = _register(c, "opencode")
        _connect(c, uid)
        data = json.loads(config.read_text(encoding="utf-8"))
        assert data["mcp"]["coffer"] == {
            "type": "local",
            "command": [_shim(tmp_path), "--agent-uid", uid],
        }
        assert data["model"] == "anthropic/claude-x"
        status = c.get(f"/api/v1/agents/{uid}/coffer-connection").json()
        assert status["state"] == "connected", status


@pytest.mark.acceptance(
    spec="agent-registry/opencode", scenario="list OpenCode servers of both config lines"
)
def test_opencode_lists_v1_and_v2_servers(tmp_path, monkeypatch):
    config = _opencode_dir(tmp_path) / "opencode.json"
    config.write_text(
        json.dumps(
            {
                "mcp": {
                    "old": {"type": "local", "command": ["npx", "old-server"]},
                    "servers": {"new": {"type": "remote", "url": "https://example.test/mcp"}},
                }
            }
        ),
        encoding="utf-8",
    )
    app = _app(tmp_path, monkeypatch, 61570)
    with _client(app) as c:
        uid = _register(c, "opencode")
        items = c.get(f"/api/v1/agents/{uid}/mcp-entries").json()["items"]
        assert {"old", "new"} <= {e["name"] for e in items}


@pytest.mark.acceptance(
    spec="agent-registry/opencode",
    scenario="deliver a skill for OpenCode into ~/.agents/skills",
)
def test_opencode_skill_lands_in_agents_skills(tmp_path, monkeypatch):
    _opencode_dir(tmp_path)
    _assert_skill_reaches_agents_skills(tmp_path, monkeypatch, "opencode", 61580)
