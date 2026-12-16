"""The two one-time startup steps the memory layer's removal left, through the
real daemon (spec agent-registry "Remove the retired session-start hook once",
spec knowledge "Move the memory hub into a knowledge collection once").

Each test boots ``create_app`` under a throwaway HOME, stops it, puts what an
older build left where it left it, and boots again — twice, because each step
must do nothing once its old state is gone.
"""

from __future__ import annotations

import json
import pathlib
import subprocess
from collections.abc import Iterator

import pytest
from starlette.testclient import TestClient

from coffer.infrastructure.agent.config_file_store import backup_dir_for
from coffer.infrastructure.daemon import config as daemon_config
from coffer.surfaces.http import feature_dependencies
from coffer.surfaces.http.app import create_app
from coffer.surfaces.http.auth import set_active_token
from tests.fixtures.keyring import install_in_memory_keyring
from tests.support.features import enable_all_in_config

_TOKEN = "test-token-retired-memory"
_HEADERS = {"X-Coffer-Token": _TOKEN, "X-Coffer-Actor": "user"}
_OLD_HOOK = "/Users/me/.coffer/bin/coffer memory session-start"


@pytest.fixture
def home(tmp_path: pathlib.Path, monkeypatch: pytest.MonkeyPatch) -> Iterator[pathlib.Path]:
    install_in_memory_keyring(monkeypatch)
    monkeypatch.setenv("HOME", str(tmp_path))
    monkeypatch.setenv("COFFER_DB_URL", f"sqlite+aiosqlite:///{tmp_path / 'c.db'}")
    monkeypatch.setenv("COFFER_PORT_RANGE_START", "59870")
    monkeypatch.setenv("COFFER_PORT_RANGE_END", "59879")
    monkeypatch.delenv(daemon_config.FEATURES_ENV, raising=False)
    enable_all_in_config()
    shim = tmp_path / "coffer-mcp-shim"
    shim.write_text("#!/bin/sh\n", encoding="utf-8")
    monkeypatch.setenv("COFFER_MCP_SHIM_PATH", str(shim))
    (tmp_path / ".claude").mkdir()
    (tmp_path / ".codex").mkdir()
    prior = feature_dependencies._feature_service
    yield tmp_path
    feature_dependencies._feature_service = prior


def _client() -> TestClient:
    set_active_token(_TOKEN)
    return TestClient(create_app(), base_url="http://localhost", headers=_HEADERS)


def _hook(command: str) -> dict[str, object]:
    return {"hooks": [{"type": "command", "command": command}]}


# --- the hook ---------------------------------------------------------------


@pytest.mark.acceptance(
    spec="agent-registry",
    scenario="the retired memory hook is removed beside the agent's own hooks",
)
def test_the_retired_memory_hook_is_removed_beside_the_agents_own_hooks(
    home: pathlib.Path,
) -> None:
    with _client() as c:
        for agent_type in ("claude_code", "codex"):
            r = c.post("/api/v1/agents", json={"type": agent_type})
            assert r.status_code == 201, r.text

    claude = home / ".claude" / "settings.json"
    codex = home / ".codex" / "hooks.json"
    claude.write_text(
        json.dumps(
            {
                "model": "opus",
                "hooks": {
                    "SessionStart": [_hook("~/bin/greet"), _hook(_OLD_HOOK)],
                    "Stop": [_hook("say done")],
                },
            }
        )
    )
    codex.write_text(
        json.dumps({"hooks": {"SessionStart": [_hook("'coffer' memory session-start")]}})
    )

    with _client():
        pass

    assert json.loads(claude.read_text()) == {
        "model": "opus",
        "hooks": {"SessionStart": [_hook("~/bin/greet")], "Stop": [_hook("say done")]},
    }
    assert json.loads(codex.read_text()) == {}
    # Each was backed up before it changed.
    assert list(backup_dir_for(claude).iterdir())
    assert list(backup_dir_for(codex).iterdir())

    before = {p: (p.read_bytes(), p.stat().st_mtime_ns) for p in (claude, codex)}
    backups = {p: sorted(backup_dir_for(p).iterdir()) for p in (claude, codex)}
    with _client():
        pass
    assert {p: (p.read_bytes(), p.stat().st_mtime_ns) for p in (claude, codex)} == before
    assert {p: sorted(backup_dir_for(p).iterdir()) for p in (claude, codex)} == backups


# --- the hub ----------------------------------------------------------------


def _git(vault: pathlib.Path, *args: str) -> str:
    return subprocess.run(
        ["git", "-C", str(vault), "-c", "user.name=t", "-c", "user.email=t@example.com", *args],
        check=True,
        capture_output=True,
        text=True,
    ).stdout


def _commit_hub(vault: pathlib.Path, files: dict[str, str]) -> None:
    """What an older build left: the hub's files, committed."""
    for rel, text in files.items():
        path = vault / "memory" / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    _git(vault, "add", "-A", "memory")
    _git(vault, "commit", "-q", "-m", "older build's memory")


def _commits_touching(vault: pathlib.Path, path: str) -> list[str]:
    return _git(vault, "log", "--format=%H", "--", path).split()


def _collections(c: TestClient) -> dict[str, str]:
    listed = c.get("/api/v1/knowledge/collections").json()["collections"]
    return {x["name"]: x["uid"] for x in listed}


@pytest.mark.acceptance(spec="knowledge", scenario="the memory hub becomes a collection")
def test_the_memory_hub_becomes_a_collection(home: pathlib.Path) -> None:
    with _client():
        pass
    vault = home / ".coffer" / "vault"
    text = "# Testing\n\nNever mock the vault.\n"
    _commit_hub(vault, {"projects/github.com-acme-payments/testing.md": text})
    head = _git(vault, "rev-parse", "HEAD").strip()

    with _client() as c:
        assert "memory" in _collections(c)
        moved = c.get(
            "/api/v1/knowledge/file",
            params={"path": "memory/projects/github.com-acme-payments/testing.md"},
        )
        assert moved.status_code == 200, moved.text

    collection = vault / "knowledge" / "memory"
    assert (collection / "README.md").read_text().startswith("# memory\n")
    assert (collection / "projects/github.com-acme-payments/testing.md").read_text() == text
    assert not (vault / "memory").exists()
    # One commit holds the collection's creation and the move.
    moves = _git(vault, "log", "--format=%H", f"{head}..HEAD", "--", "memory").split()
    assert len(moves) == 1
    changed = set(_git(vault, "show", "--no-renames", "--name-only", "--format=", moves[0]).split())
    assert changed == {
        "memory/projects/github.com-acme-payments/testing.md",
        "knowledge/memory/README.md",
        "knowledge/memory/projects/github.com-acme-payments/testing.md",
        "resources/knowledge/memory.json",
    }

    after = _git(vault, "rev-parse", "HEAD").strip()
    with _client() as c:
        assert list(_collections(c)).count("memory") == 1
    assert _commits_touching(vault, "knowledge/memory")[0] == moves[0]
    assert (
        _git(vault, "log", "--format=%H", f"{after}..HEAD", "--", "knowledge/memory").split() == []
    )


@pytest.mark.acceptance(
    spec="knowledge", scenario="a taken name moves the hub to the next free one"
)
def test_a_taken_name_moves_the_hub_to_the_next_free_one(home: pathlib.Path) -> None:
    with _client() as c:
        r = c.post("/api/v1/knowledge/collections", json={"name": "memory", "template": "blank"})
        assert r.status_code == 201, r.text
    vault = home / ".coffer" / "vault"
    own = {p.relative_to(vault): p.read_bytes() for p in (vault / "knowledge/memory").rglob("*")}
    _commit_hub(vault, {"projects/p/notes.md": "one note\n"})

    with _client() as c:
        assert {"memory", "memory-2"} <= set(_collections(c))

    assert (vault / "knowledge/memory-2/projects/p/notes.md").read_text() == "one note\n"
    assert {
        p.relative_to(vault): p.read_bytes() for p in (vault / "knowledge/memory").rglob("*")
    } == own
    assert not (vault / "memory").exists()


@pytest.mark.acceptance(
    spec="knowledge", scenario="an empty memory hub is removed without a collection"
)
def test_an_empty_memory_hub_is_removed_without_a_collection(home: pathlib.Path) -> None:
    with _client():
        pass
    vault = home / ".coffer" / "vault"
    (vault / "memory" / "projects" / "a").mkdir(parents=True)
    (vault / "memory" / "projects" / "b").mkdir(parents=True)

    with _client() as c:
        assert not any(n.startswith("memory") for n in _collections(c))

    assert not (vault / "memory").exists()
    knowledge = vault / "knowledge"
    assert not knowledge.exists() or not any(
        p.name.startswith("memory") for p in knowledge.iterdir()
    )
