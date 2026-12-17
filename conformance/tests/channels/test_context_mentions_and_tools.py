"""T6: quote/forward context, builtin channel tools, read-thread CLI/tool and KB privacy."""

from __future__ import annotations

import json
from pathlib import Path

from capabilities import requires
from fakes.seatalk import FakeSeaTalkServer
from tests.channels.seatalk_helpers import add_seatalk_channel, pair_seatalk
from tests.channels.test_persistent_conversation import start_events


def _latest_prompt(home: Path) -> str:
    starts = start_events(home)
    assert starts
    return starts[-1]["prompt"]


def _captured(path: Path) -> dict:
    lines = [line for line in path.read_text().splitlines() if line.strip()]
    assert lines, f"no captured output at {path}"
    return json.loads(lines[-1])


@requires("channels.quote_forward", "channels.telegram", "channels.seatalk")
def test_quote_and_forward_context_are_folded_into_prompt(driver, isolated_home: Path) -> None:
    with FakeSeaTalkServer() as st:
        add_seatalk_channel(driver, st, isolated_home)
        pair_seatalk(driver, st)
        st.inject_quote(
            chat_id="emp-1",
            quoted_message_id="m-orig",
            quoted_text="original quoted body",
            text="explain this",
        )
        st.wait_for_sent(lambda m: "explain this" in m.text, timeout=10)
        prompt = _latest_prompt(isolated_home)
        assert "[Quoted message]" in prompt and "original quoted body" in prompt

        st.inject_forwarded(employee_code="emp-1", texts=("fwd alpha", "fwd beta"))
        st.wait_for_sent(lambda m: "fwd beta" in m.text, timeout=10)
        prompt = _latest_prompt(isolated_home)
        assert "[Forwarded messages]" in prompt
        assert "fwd alpha" in prompt and "fwd beta" in prompt


@requires(
    "channels.notify_tool",
    "channels.read_thread_tool",
    "channels.seatalk",
    "channels.people_places",
    "channels.telegram",
)
def test_builtin_notify_read_thread_and_turn_token_auth(
    driver, isolated_home: Path
) -> None:
    with FakeSeaTalkServer() as st:
        add_seatalk_channel(driver, st, isolated_home)
        pair_seatalk(driver, st)

        search = driver.cli("tool", "search", "channel", "--json")
        assert search.exit_code == 0, search.stderr
        hit_names = {hit["name"] for hit in search.json()["hits"]}
        assert "coffer__channel_notify" in hit_names or "coffer__channel_read_thread" in hit_names

        notify = driver.cli(
            "tool",
            "call",
            "coffer__channel_notify",
            "--args",
            json.dumps({"text": "via builtin tool"}),
            "--json",
        )
        assert notify.exit_code == 0, notify.stderr
        assert notify.json()["ok"] is True
        st.wait_for_sent(lambda m: "via builtin tool" in m.text, timeout=10)

        # Without a turn token, read-thread and the builtin tool are rejected.
        no_token = driver.cli("channel", "read-thread", "--json")
        assert no_token.exit_code != 0
        no_token_tool = driver.cli(
            "tool",
            "call",
            "coffer__channel_read_thread",
            "--args",
            json.dumps({"chat_id": "emp-1", "chat_kind": "direct", "thread_id": ""}),
            "--json",
        )
        assert no_token_tool.exit_code != 0

        for idx in range(8):
            st.inject_thread_message(
                "direct", "emp-1", "", text=f"history {idx}", message_id=f"hist-{idx}"
            )
        cap_tool = isolated_home / "capture-tool.jsonl"
        cap_cli = isolated_home / "capture-cli.jsonl"
        script_path = isolated_home / "fake-agent-script.json"
        script = json.loads(script_path.read_text())
        script["rules"] = [
            {
                "match_prompt_contains": "read thread tool turn",
                "run_command": [
                    "$COFFER_BIN",
                    "tool",
                    "call",
                    "coffer__channel_read_thread",
                    "--args",
                    json.dumps({"chat_id": "emp-1", "chat_kind": "direct", "thread_id": "", "limit": 3}),
                    "--json",
                ],
                "capture_output": str(cap_tool),
                "reply": "tool read done",
            },
            {
                "match_prompt_contains": "read thread cli turn",
                "run_command": [
                    "$COFFER_BIN",
                    "channel",
                    "read-thread",
                    "--limit",
                    "5",
                    "--json",
                ],
                "capture_output": str(cap_cli),
                "reply": "cli read done",
            },
        ]
        script_path.write_text(json.dumps(script))

        st.inject_dm(employee_code="emp-1", text="read thread tool turn")
        st.wait_for_sent(lambda m: "tool read done" in m.text, timeout=10)
        entry = _captured(cap_tool)
        assert entry["exit_code"] == 0, entry
        tool_payload = json.loads(entry["stdout"])
        assert tool_payload["ok"] is True
        page = tool_payload["output"]
        assert len(page["messages"]) == 3
        assert page["has_more"] is True
        assert page["messages"][-1]["text"] == "history 7"

        st.inject_dm(employee_code="emp-1", text="read thread cli turn")
        st.wait_for_sent(lambda m: "cli read done" in m.text, timeout=10)
        entry = _captured(cap_cli)
        assert entry["exit_code"] == 0, entry
        cli_page = json.loads(entry["stdout"])
        assert len(cli_page["messages"]) == 5
        assert cli_page["has_more"] is True
        assert cli_page["messages"][-1]["text"] == "history 7"


@requires("channels.seatalk", "channels.group_mention")
def test_group_turn_token_filters_private_knowledge_collections(
    driver, isolated_home: Path
) -> None:
    vault = driver.vault()
    knowledge = vault / "knowledge"
    (knowledge / "public").mkdir(parents=True, exist_ok=True)
    (knowledge / "private").mkdir(parents=True, exist_ok=True)
    (knowledge / "public" / "README.md").write_text("# Public collection\n")
    (knowledge / "public" / "doc.md").write_text("# Public Doc\npublic secretword content\n")
    (knowledge / "private" / "README.md").write_text(
        "# Private collection\n\nvisibility: private\nallow_group_chat: false\n"
    )
    (knowledge / "private" / "doc.md").write_text("# Private Doc\nprivate secretword content\n")

    with FakeSeaTalkServer() as st:
        add_seatalk_channel(driver, st, isolated_home)
        pair_seatalk(driver, st)
        cap_group = isolated_home / "kb-group.jsonl"
        cap_direct = isolated_home / "kb-direct.jsonl"
        script_path = isolated_home / "fake-agent-script.json"
        script = json.loads(script_path.read_text())
        script["rules"] = [
            {
                "match_prompt_contains": "kb group turn",
                "run_command": ["$COFFER_BIN", "kb", "search", "secretword", "--json"],
                "capture_output": str(cap_group),
                "reply": "group search done",
            },
            {
                "match_prompt_contains": "kb direct turn",
                "run_command": ["$COFFER_BIN", "kb", "search", "secretword", "--json"],
                "capture_output": str(cap_direct),
                "reply": "direct search done",
            },
        ]
        script_path.write_text(json.dumps(script))

        st.inject_group_message(
            group_id="g-kb", sender_id="emp-1", text="@Bot kb group turn", thread_id="t-kb"
        )
        st.wait_for_sent(lambda m: m.chat_kind == "group" and "group search done" in m.text, timeout=10)
        group_entry = _captured(cap_group)
        assert group_entry["exit_code"] == 0, group_entry
        group_paths = [doc["path"] for doc in json.loads(group_entry["stdout"])["docs"]]
        assert any("public" in p for p in group_paths), group_paths
        assert not any("private" in p for p in group_paths), group_paths

        st.inject_dm(employee_code="emp-1", text="kb direct turn")
        st.wait_for_sent(lambda m: "direct search done" in m.text, timeout=10)
        direct_entry = _captured(cap_direct)
        assert direct_entry["exit_code"] == 0, direct_entry
        direct_paths = [doc["path"] for doc in json.loads(direct_entry["stdout"])["docs"]]
        assert any("private" in p for p in direct_paths), direct_paths
        assert any("public" in p for p in direct_paths), direct_paths
