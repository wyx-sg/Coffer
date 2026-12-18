"""One-time startup cleanup of records and Cursor leftovers removed from Coffer.

Boots the real ``create_app`` over a throwaway HOME with old local resource
records, a Cursor MCP config and Cursor skill links in place, then checks what
the first and second starts leave behind (spec agent-registry "Retire records of
removed agent types at startup").
"""

from __future__ import annotations

import json
import logging
import pathlib
from collections.abc import Iterator

import pytest
from starlette.testclient import TestClient

from coffer.domain.vault.document import ResourceDocument
from coffer.infrastructure.agent.config_file_store import backup_dir_for
from coffer.infrastructure.daemon import config as daemon_config
from coffer.surfaces.http import feature_dependencies
from coffer.surfaces.http.app import create_app
from coffer.surfaces.http.auth import set_active_token
from tests.fixtures.keyring import install_in_memory_keyring
from tests.support.features import enable_all_in_config

_TOKEN = "test-token-retired-removed-layers"
_HEADERS = {"X-Coffer-Token": _TOKEN, "X-Coffer-Actor": "user"}


@pytest.fixture
def home(tmp_path: pathlib.Path, monkeypatch: pytest.MonkeyPatch) -> Iterator[pathlib.Path]:
    install_in_memory_keyring(monkeypatch)
    monkeypatch.setenv("HOME", str(tmp_path))
    monkeypatch.setenv("COFFER_DB_URL", f"sqlite+aiosqlite:///{tmp_path / 'c.db'}")
    monkeypatch.setenv("COFFER_PORT_RANGE_START", "61490")
    monkeypatch.setenv("COFFER_PORT_RANGE_END", "61499")
    monkeypatch.delenv(daemon_config.FEATURES_ENV, raising=False)
    enable_all_in_config()
    shim = tmp_path / "coffer-mcp-shim"
    shim.write_text("#!/bin/sh\n", encoding="utf-8")
    monkeypatch.setenv("COFFER_MCP_SHIM_PATH", str(shim))
    (tmp_path / ".claude").mkdir()
    prior = feature_dependencies._feature_service
    yield tmp_path
    feature_dependencies._feature_service = prior


def _client() -> TestClient:
    set_active_token(_TOKEN)
    return TestClient(create_app(), base_url="http://localhost", headers=_HEADERS)


def _write_resource(
    home: pathlib.Path,
    *,
    kind: str,
    name: str,
    uid: str,
    config: dict[str, object],
) -> pathlib.Path:
    path = home / ".coffer" / "local" / "resources" / kind / f"{name}.json"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(
        ResourceDocument(
            kind=kind,
            name=name,
            uid=uid,
            config=config,
            created_at="2026-01-01T00:00:00+00:00",
        ).to_bytes()
    )
    return path


@pytest.mark.acceptance(spec="agent-registry", scenario="remove retired agent records at startup")
def test_old_agent_and_scheduled_task_records_are_removed_once(
    home: pathlib.Path, caplog: pytest.LogCaptureFixture
) -> None:
    cursor = _write_resource(
        home, kind="agent", name="cursor", uid="a" * 32, config={"type": "cursor"}
    )
    deepseek = _write_resource(
        home,
        kind="agent",
        name="deepseek-harness",
        uid="b" * 32,
        config={"type": "deepseek_harness"},
    )
    claude = _write_resource(
        home,
        kind="agent",
        name="claude-code",
        uid="c" * 32,
        config={"type": "claude_code", "config_dir": str(home / ".claude")},
    )
    task = _write_resource(
        home,
        kind="scheduled_task",
        name="daily",
        uid="d" * 32,
        config={"cwd": str(home)},
    )
    assert cursor.exists() and deepseek.exists() and claude.exists() and task.exists()

    with caplog.at_level(logging.INFO), _client() as c:
        r = c.get("/api/v1/agents")
        assert r.status_code == 200, r.text
        items = r.json()["items"]
        assert [(x["type"], x["name"]) for x in items] == [("claude_code", "claude-code")]

    assert not cursor.exists()
    assert not deepseek.exists()
    assert claude.exists()
    assert not task.exists()
    assert not task.parent.exists()
    removed = [
        record.getMessage()
        for record in caplog.records
        if record.getMessage().startswith("retired.")
        and record.getMessage().split(maxsplit=1)[0].endswith(".removed")
    ]
    assert len(removed) == 3, removed
    assert any("a" * 32 in line and "type=cursor" in line for line in removed)
    assert any("b" * 32 in line and "type=deepseek_harness" in line for line in removed)
    assert any(str(task) in line for line in removed)

    # A second start is a no-op and still answers the Agents page.
    with _client() as c:
        r = c.get("/api/v1/agents")
        assert r.status_code == 200, r.text
        assert [x["name"] for x in r.json()["items"]] == ["claude-code"]


@pytest.mark.acceptance(spec="agent-registry", scenario="remove Cursor leftovers at startup")
def test_cursor_mcp_entry_is_removed_with_backup_and_only_coffer_links_are_removed(
    home: pathlib.Path,
) -> None:
    mcp_path = home / ".cursor" / "mcp.json"
    mcp_path.parent.mkdir(parents=True)
    original = (
        json.dumps(
            {
                "mcpServers": {
                    "coffer": {
                        "command": "/Applications/Coffer.app/Contents/MacOS/coffer-mcp-shim",
                        "args": ["--agent-uid", "a" * 32],
                    },
                    "mine": {"command": "my-mcp", "args": ["--port", "9000"]},
                },
                "theme": "dark",
            },
            indent=2,
        )
        + "\n"
    )
    mcp_path.write_text(original, encoding="utf-8")

    vault_skill = home / ".coffer" / "vault" / "skills" / "shared-skill"
    vault_skill.mkdir(parents=True)
    vault_other = home / ".coffer" / "vault" / "knowledge" / "notes"
    vault_other.mkdir(parents=True)
    derived_skill = home / ".coffer" / "derived" / "skills" / "derived-skill"
    derived_skill.mkdir(parents=True)
    user_skill = home / "my-skills" / "user-skill"
    user_skill.mkdir(parents=True)
    skills_dir = home / ".cursor" / "skills"
    skills_dir.mkdir()
    coffer_link = skills_dir / "shared-skill"
    coffer_link.symlink_to(vault_skill)
    derived_link = skills_dir / "derived-skill"
    derived_link.symlink_to(derived_skill)
    non_skill_vault_link = skills_dir / "vault-notes"
    non_skill_vault_link.symlink_to(vault_other)
    user_link = skills_dir / "user-skill"
    user_link.symlink_to(user_skill)
    user_folder = skills_dir / "user-folder"
    user_folder.mkdir()
    (user_folder / "SKILL.md").write_text("mine\n", encoding="utf-8")

    with _client() as c:
        assert c.get("/api/v1/agents").status_code == 200

    assert json.loads(mcp_path.read_text(encoding="utf-8")) == {
        "mcpServers": {"mine": {"command": "my-mcp", "args": ["--port", "9000"]}},
        "theme": "dark",
    }
    backups = sorted(path for path in backup_dir_for(mcp_path).iterdir() if path.is_file())
    assert backups and backups[-1].read_text(encoding="utf-8") == original
    assert not coffer_link.exists() and not coffer_link.is_symlink()
    assert not derived_link.exists() and not derived_link.is_symlink()
    assert (
        non_skill_vault_link.is_symlink()
        and non_skill_vault_link.resolve() == vault_other.resolve()
    )
    assert user_link.is_symlink() and user_link.resolve() == user_skill.resolve()
    assert (user_folder / "SKILL.md").read_text(encoding="utf-8") == "mine\n"

    # A second start changes neither file and writes no new backup.
    before = (mcp_path.read_bytes(), len(backups))
    with _client() as c:
        assert c.get("/api/v1/agents").status_code == 200
    assert (mcp_path.read_bytes(), len(list(backup_dir_for(mcp_path).iterdir()))) == before
