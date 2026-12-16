"""The retired session-start hook's removal, as text (spec agent-registry
"Remove the retired session-start hook once")."""

from __future__ import annotations

import json

import pytest

from coffer.infrastructure.agent.retired_memory_hook import is_retired_hook, strip_retired_hooks


def _hook(command: str) -> dict[str, object]:
    return {"type": "command", "command": command}


@pytest.mark.parametrize(
    "command",
    [
        "coffer memory session-start",
        "/Users/me/.coffer/bin/coffer memory session-start",
        "'/path with space/coffer' memory session-start",
    ],
)
def test_the_retired_hook_is_recognised_under_any_cli_path(command: str) -> None:
    assert is_retired_hook(command)


@pytest.mark.parametrize(
    "command", ["memory session-start", "coffer memory", "echo 'unclosed", 42, None, "say done"]
)
def test_anything_else_is_not_the_retired_hook(command: object) -> None:
    assert not is_retired_hook(command)


def test_only_coffers_hook_leaves_a_group_it_shares() -> None:
    text = json.dumps(
        {
            "hooks": {
                "SessionStart": [
                    {
                        "matcher": "x",
                        "hooks": [_hook("greet"), _hook("coffer memory session-start")],
                    }
                ]
            }
        }
    )
    out = json.loads(strip_retired_hooks(text) or "")
    assert out == {"hooks": {"SessionStart": [{"matcher": "x", "hooks": [_hook("greet")]}]}}


def test_an_emptied_event_and_hooks_key_are_dropped_and_other_keys_kept() -> None:
    text = json.dumps(
        {"a": 1, "hooks": {"SessionStart": [{"hooks": [_hook("coffer memory session-start")]}]}}
    )
    assert json.loads(strip_retired_hooks(text) or "") == {"a": 1}


@pytest.mark.parametrize(
    "text",
    [
        None,
        "",
        "not json",
        "[]",
        json.dumps({"hooks": []}),
        json.dumps({"hooks": {"Stop": [{"hooks": [_hook("say done")]}]}}),
        json.dumps({"hooks": {"Stop": "odd"}}),
    ],
)
def test_a_file_without_the_hook_is_left_alone(text: str | None) -> None:
    assert strip_retired_hooks(text) is None
