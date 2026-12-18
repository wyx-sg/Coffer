"""Acceptance coverage, over the real app, for the per-type agent-registry facets.

Each test boots ``create_app`` against a temp ``HOME`` (so the type's standard
config directory — ``~/.claude`` or ``~/.codex`` — is a temp tree), registers an
agent through ``POST /api/v1/agents`` and drives the same routes the web UI and
the CLI call. Nothing here reads or writes the real home directory.
"""

from __future__ import annotations

import json
import pathlib
import re
import tomllib

import pytest
from starlette.testclient import TestClient

from coffer.surfaces.http.app import create_app
from coffer.surfaces.http.auth import set_active_token
from tests.support.audit_read import audit_get
from tests.support.facets import put_programs_on_path

TOKEN = "test-token-agent-type-scenarios"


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


def _register(c: TestClient, agent_type: str, name: str) -> str:
    r = c.post("/api/v1/agents", json={"type": agent_type, "name": name})
    assert r.status_code == 201, r.text
    return r.json()["uid"]


def _audit_count(c: TestClient) -> int:
    r = audit_get(c)
    assert r.status_code == 200, r.text
    return len(r.json()["entries"])


# ---------------------------------------------------------------------------
# agent-registry/claude-code
# ---------------------------------------------------------------------------


@pytest.mark.acceptance(
    spec="agent-registry/claude-code", scenario="discover Claude Code by its config directory"
)
def test_claude_code_is_found_and_defaults_to_dot_claude(tmp_path, monkeypatch):
    (tmp_path / ".claude").mkdir()
    put_programs_on_path(monkeypatch, tmp_path / "bin", {"claude": "2.1.281 (Claude Code)"})
    app = _app(tmp_path, monkeypatch, 61110)
    with _client(app) as c:
        cands = {x["type"]: x for x in c.get("/api/v1/agents/candidates").json()["candidates"]}
        assert cands["claude_code"]["config_dir"] == str(tmp_path / ".claude")
        assert cands["claude_code"]["state"] == "installed_active"
        assert cands["claude_code"]["version"]

        uid = _register(c, "claude_code", "cc")
        assert c.get(f"/api/v1/agents/{uid}").json()["config_dir"] == str(tmp_path / ".claude")


def _claude_mcp_fixture(tmp_path: pathlib.Path) -> tuple[pathlib.Path, pathlib.Path]:
    claude_dir = tmp_path / ".claude"
    claude_dir.mkdir(exist_ok=True)
    global_cfg = tmp_path / ".claude.json"
    global_cfg.write_text(
        json.dumps(
            {
                "mcpServers": {
                    "only-global": {"command": "g-cmd"},
                    "both": {"command": "uvx", "args": ["both-global"]},
                }
            }
        ),
        encoding="utf-8",
    )
    settings = claude_dir / "settings.json"
    settings.write_text(
        json.dumps(
            {
                "mcpServers": {
                    "only-settings": {"url": "https://s.example/mcp", "type": "http"},
                    "both": {"command": "uvx", "args": ["both-settings"]},
                }
            }
        ),
        encoding="utf-8",
    )
    return global_cfg, settings


@pytest.mark.acceptance(
    spec="agent-registry/claude-code",
    scenario="list MCP entries from both Claude Code config files",
)
def test_claude_mcp_entries_come_from_both_files_without_enabled(tmp_path, monkeypatch):
    _claude_mcp_fixture(tmp_path)
    app = _app(tmp_path, monkeypatch, 61120)
    with _client(app) as c:
        uid = _register(c, "claude_code", "cc")

        r = c.get(f"/api/v1/agents/{uid}/mcp-entries")

        assert r.status_code == 200, r.text
        pairs = sorted((e["name"], e["source"]) for e in r.json()["items"])
        assert pairs == [
            ("both", "global"),
            ("both", "settings"),
            ("only-global", "global"),
            ("only-settings", "settings"),
        ]
        assert all(e["enabled"] is None for e in r.json()["items"])


@pytest.mark.acceptance(
    spec="agent-registry/claude-code",
    scenario="reject an ambiguous MCP entry removal without a source",
)
def test_claude_ambiguous_removal_is_rejected_and_writes_nothing(tmp_path, monkeypatch):
    global_cfg, settings = _claude_mcp_fixture(tmp_path)
    app = _app(tmp_path, monkeypatch, 61130)
    with _client(app) as c:
        uid = _register(c, "claude_code", "cc")
        g_before, s_before = global_cfg.read_bytes(), settings.read_bytes()

        r = c.delete(f"/api/v1/agents/{uid}/mcp-entries/both")

        assert r.status_code == 422, r.text
        assert r.json()["error"]["code"] == "MCP_ENTRY_SOURCE_AMBIGUOUS"
        assert global_cfg.read_bytes() == g_before
        assert settings.read_bytes() == s_before


def _claude_session_line(sid: str, cwd: str, text: str) -> str:
    return json.dumps(
        {
            "type": "user",
            "cwd": cwd,
            "sessionId": sid,
            "timestamp": "2026-06-01T00:00:00Z",
            "message": {"role": "user", "content": text},
        }
    )


# ---------------------------------------------------------------------------
# agent-registry/codex
# ---------------------------------------------------------------------------

_CODEX_INTERNAL_TABLES = """\
[marketplaces.m1]
source_type = "git"
source = "https://example.com/m1.git"

[hooks.state.pre]
last_run = "2026-06-01T00:00:00Z"

[projects."/work/repo"]
trust_level = "trusted"
"""

_CODEX_CONFIG = (
    """\
# the user's own notes about this file
model = "gpt-5-codex"

[mcp_servers.fetcher]
command = "uvx"
args = ["mcp-fetch"]

[mcp_servers.search]
url = "https://search.example/mcp"
enabled = false

[plugins."p1@m1"]
enabled = true

[plugins."p2@m1"]
enabled = true

"""
    + _CODEX_INTERNAL_TABLES
)


def _codex_fixture(tmp_path: pathlib.Path, config: str = _CODEX_CONFIG) -> pathlib.Path:
    codex_dir = tmp_path / ".codex"
    codex_dir.mkdir(exist_ok=True)
    (codex_dir / "config.toml").write_text(config, encoding="utf-8")
    (codex_dir / "plugins" / "cache" / "m1" / "p1").mkdir(parents=True, exist_ok=True)
    return codex_dir


@pytest.mark.acceptance(
    spec="agent-registry/codex", scenario="discover Codex by its config directory"
)
def test_codex_is_found_and_defaults_to_dot_codex(tmp_path, monkeypatch):
    (tmp_path / ".codex").mkdir()
    put_programs_on_path(monkeypatch, tmp_path / "bin", {"codex": "codex-cli 0.155.1"})
    app = _app(tmp_path, monkeypatch, 61200)
    with _client(app) as c:
        cands = {x["type"]: x for x in c.get("/api/v1/agents/candidates").json()["candidates"]}
        assert cands["codex"]["config_dir"] == str(tmp_path / ".codex")
        assert cands["codex"]["state"] == "installed_active"

        uid = _register(c, "codex", "cx")
        assert c.get(f"/api/v1/agents/{uid}").json()["config_dir"] == str(tmp_path / ".codex")


@pytest.mark.acceptance(
    spec="agent-registry/codex", scenario="report the enabled flag of Codex MCP entries"
)
def test_codex_mcp_entries_report_enabled(tmp_path, monkeypatch):
    _codex_fixture(tmp_path)
    app = _app(tmp_path, monkeypatch, 61240)
    with _client(app) as c:
        uid = _register(c, "codex", "cx")

        items = {e["name"]: e for e in c.get(f"/api/v1/agents/{uid}/mcp-entries").json()["items"]}

        assert items["search"]["source"] == items["fetcher"]["source"] == "config"
        assert items["search"]["enabled"] is False
        assert items["fetcher"]["enabled"] is True


def _table_text(config_text: str, header: str) -> str:
    """The text of one ``[header]`` table, up to the next table header."""
    match = re.search(
        rf"^\[{re.escape(header)}\]\n(?:(?!\[).*\n?)*", config_text, flags=re.MULTILINE
    )
    assert match is not None, f"table [{header}] missing from:\n{config_text}"
    return match.group(0).rstrip("\n")


@pytest.mark.acceptance(
    spec="agent-registry/codex",
    scenario="keep internal-state tables byte-identical across every write",
)
def test_codex_internal_state_tables_survive_every_write(tmp_path, monkeypatch):
    codex_dir = _codex_fixture(tmp_path)
    config = codex_dir / "config.toml"
    headers = ("marketplaces.m1", "hooks.state.pre", 'projects."/work/repo"')
    original = {h: _table_text(config.read_text(encoding="utf-8"), h) for h in headers}
    app = _app(tmp_path, monkeypatch, 61290)
    with _client(app) as c:
        uid = _register(c, "codex", "cx")
        writes = [
            lambda: c.post(f"/api/v1/agents/{uid}/coffer-connection"),
            lambda: c.delete(f"/api/v1/agents/{uid}/mcp-entries/fetcher"),
        ]
        for write in writes:
            r = write()
            assert r.status_code in (200, 204), r.text
            text = config.read_text(encoding="utf-8")
            for h in headers:
                assert _table_text(text, h) == original[h], h
        # Every write landed — the loop above did not pass on untouched files.
        data = tomllib.loads(config.read_text(encoding="utf-8"))
        assert "coffer" in data["mcp_servers"]
        assert "fetcher" not in data["mcp_servers"]
