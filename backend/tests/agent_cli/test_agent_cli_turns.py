"""Each agent's own command line runs a whole Coffer turn (spec chat "Run a
turn through the agent's one-shot command").

Runs in the ``agent-cli`` CI job with ``COFFER_SMOKE_AGENT_CLI=1``, like
``test_agent_cli_smoke``. OpenCode answers from a stand-in model server through
the same adapter the daemon uses: one tool call, its result, an answer, and a
second turn on the same session; OpenCode deletes that session through its own
command.
"""

from __future__ import annotations

import json
import os
import pathlib
import shutil
from typing import Any

import pytest

from coffer.domain.agent.native_sessions import NativeSessionNotFound
from coffer.domain.chat.events import MessageEnd, TextDelta, ToolCall, ToolResult, TurnDone
from coffer.infrastructure.agent.cli_native_sessions import OpenCodeNativeSessions
from coffer.infrastructure.chat.cli_turn import CliAgent, CliTurnAdapter
from coffer.infrastructure.chat.opencode_run import OpenCodeRun

from .fake_responses import TEXT, StandIn

pytestmark = pytest.mark.skipif(
    os.environ.get("COFFER_SMOKE_AGENT_CLI") != "1",
    reason="runs in the agent-cli CI job, which installs the agents",
)


def _program(name: str) -> str:
    found = shutil.which(name)
    if found is None:
        pytest.skip(f"{name} is not installed")
    return found


async def _turn(
    agent: CliAgent, binary: str, cwd: pathlib.Path, env: dict[str, str], resume: str | None
) -> tuple[list[Any], list[str]]:
    saved: list[str] = []

    async def sink(session_id: str) -> None:
        saved.append(session_id)

    adapter = CliTurnAdapter(
        agent=agent,
        binary=binary,
        cwd=str(cwd),
        env=env,
        model="stand-in",
        resume_session=resume,
        on_session=sink,
        system_context="COFFER-SMOKE-NOTE: you are answering a phone.",
    )
    events = [e async for e in await adapter.run_turn("say hi")]
    return [e for e in events if type(e).__name__ != "TurnProgress"], saved


def _assert_whole_turn(events: list[Any]) -> None:
    kinds = [type(e) for e in events]
    assert ToolCall in kinds and ToolResult in kinds, events
    assert TextDelta(text=TEXT) in events and MessageEnd() in events, events
    assert isinstance(events[-1], TurnDone), events


def _context_reached(seen: list[dict[str, Any]]) -> bool:
    return any("COFFER-SMOKE-NOTE" in json.dumps(s["req"]) for s in seen)


async def test_opencode_runs_a_turn_and_resumes_it(
    tmp_path: pathlib.Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    opencode = _program("opencode")
    monkeypatch.setenv("HOME", str(tmp_path))
    for key in [k for k in os.environ if k.startswith("XDG_")]:
        monkeypatch.delenv(key)
    work = tmp_path / "work"
    work.mkdir()
    with StandIn() as upstream:
        config = tmp_path / ".config" / "opencode" / "opencode.json"
        config.parent.mkdir(parents=True)
        config.write_text(
            json.dumps(
                {
                    "provider": {
                        "coffer": {
                            "npm": "@ai-sdk/openai",
                            "name": "Coffer",
                            "options": {"baseURL": upstream.base_url, "apiKey": "cfr_smoke"},
                            "models": {
                                "stand-in": {
                                    "name": "stand-in",
                                    "limit": {"context": 100_000, "output": 32_000},
                                }
                            },
                        }
                    }
                }
            )
        )
        events, saved = await _turn(OpenCodeRun(), opencode, work, {}, None)
        _assert_whole_turn(events)
        assert saved and saved[0].startswith("ses_")
        assert _context_reached(upstream.seen)
        again, saved_again = await _turn(OpenCodeRun(), opencode, work, {}, saved[0])
        assert isinstance(again[-1], TurnDone), again
        assert saved_again == [], "the same session was continued"

    # OpenCode deletes the session through its own command; deleting it again is not found.
    sessions = OpenCodeNativeSessions(which=lambda _p: opencode, env=dict)
    config_dir = tmp_path / ".config" / "opencode"
    await sessions.delete(config_dir, saved[0])
    with pytest.raises(NativeSessionNotFound):
        await sessions.delete(config_dir, saved[0])
