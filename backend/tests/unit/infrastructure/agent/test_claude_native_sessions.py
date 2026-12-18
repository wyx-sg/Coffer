"""``ClaudeNativeSessions`` changes sessions through the Agent SDK.

The SDK functions are replaced with fakes (``monkeypatch``); the tests cover the
``CLAUDE_CONFIG_DIR`` handling and the error mapping.
"""

from __future__ import annotations

import os
import pathlib

import claude_agent_sdk
import pytest

from coffer.domain.agent.native_sessions import NativeSessionInvalid, NativeSessionNotFound
from coffer.infrastructure.agent.claude_native_sessions import ClaudeNativeSessions


@pytest.fixture
def home(tmp_path: pathlib.Path, monkeypatch: pytest.MonkeyPatch) -> pathlib.Path:
    monkeypatch.setenv("HOME", str(tmp_path))
    monkeypatch.delenv("CLAUDE_CONFIG_DIR", raising=False)
    return tmp_path


async def test_a_custom_config_dir_is_set_around_the_call_and_restored(
    home: pathlib.Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    seen: list[tuple[str, str | None]] = []

    def rename(session_id: str, title: str) -> None:
        seen.append((session_id, os.environ.get("CLAUDE_CONFIG_DIR")))

    monkeypatch.setattr(claude_agent_sdk, "rename_session", rename)
    custom = home / "work-claude"
    source = ClaudeNativeSessions()

    await source.rename(custom, "s1", "One")
    await source.rename(home / ".claude", "s2", "Two")

    assert seen == [("s1", str(custom)), ("s2", None)]
    assert "CLAUDE_CONFIG_DIR" not in os.environ


async def test_an_existing_variable_is_restored_after_the_call(
    home: pathlib.Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("CLAUDE_CONFIG_DIR", "/previous")
    seen: list[str | None] = []

    def delete(session_id: str) -> None:
        seen.append(os.environ.get("CLAUDE_CONFIG_DIR"))

    monkeypatch.setattr(claude_agent_sdk, "delete_session", delete)

    await ClaudeNativeSessions().delete(home / "other", "s1")

    assert seen == [str(home / "other")]
    assert os.environ["CLAUDE_CONFIG_DIR"] == "/previous"


@pytest.mark.acceptance(
    spec="agent-registry/claude-code", scenario="rename and delete go through the SDK"
)
async def test_rename_and_delete_call_the_sdk_and_map_its_errors(
    home: pathlib.Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    calls: list[tuple[str, tuple[str, ...], str | None]] = []

    def rename(session_id: str, title: str) -> None:
        calls.append(("rename", (session_id, title), os.environ.get("CLAUDE_CONFIG_DIR")))
        if session_id == "bad":
            raise ValueError("Invalid session_id: bad")

    def delete(session_id: str) -> None:
        calls.append(("delete", (session_id,), os.environ.get("CLAUDE_CONFIG_DIR")))
        raise FileNotFoundError(session_id)

    monkeypatch.setattr(claude_agent_sdk, "rename_session", rename)
    monkeypatch.setattr(claude_agent_sdk, "delete_session", delete)
    source = ClaudeNativeSessions()
    custom = home / "work-claude"

    await source.rename(custom, "s1", "New")
    with pytest.raises(NativeSessionInvalid):
        await source.rename(custom, "bad", "New")
    with pytest.raises(NativeSessionNotFound):
        await source.delete(home / ".claude", "s2")

    assert calls[0] == ("rename", ("s1", "New"), str(custom))
    assert calls[2] == ("delete", ("s2",), None)
