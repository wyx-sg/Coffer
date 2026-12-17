"""T2: persistent thread-bound conversations, native resume, place and idle rollover."""

from __future__ import annotations

import json
import time
from pathlib import Path

from capabilities import requires
from fakes.telegram import FakeTelegramServer
from tests.channels.test_pairing_and_gate import add_telegram_channel, wait_until


def start_events(home: Path, agent: str | None = None) -> list[dict]:
    log = home / "fake-agent.jsonl"
    if not log.exists():
        return []
    events = []
    for line in log.read_text().splitlines():
        if not line.strip():
            continue
        try:
            parsed = json.loads(line)
        except json.JSONDecodeError:
            continue
        if parsed.get("event") == "start" and (agent is None or parsed.get("agent") == agent):
            events.append(parsed)
    return events


def pair(driver, tg: FakeTelegramServer) -> None:
    code = driver.cli("channel", "pair", "tg", "--json").json()["code"]
    tg.inject_message(chat_id=1001, text=f"/start {code}", user_id=1001, username="owner")
    tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "Paired" in m["text"])


@requires("channels.persistent_conversation", "channels.auto_resume", "channels.telegram")
def test_claude_resumes_native_session_and_resume_lists_place(driver, isolated_home: Path) -> None:
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg)
        pair(driver, tg)
        tg.inject_message(chat_id=1001, text="first message", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "first message" in m["text"], timeout=10)
        tg.inject_message(chat_id=1001, text="second message", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "second message" in m["text"], timeout=10)
        starts = start_events(isolated_home, "claude")
        assert len(starts) >= 2
        assert starts[0]["resume_id"] is None
        assert starts[1]["resume_id"] == starts[0]["session_id"]
        assert starts[1]["session_id"] == starts[0]["session_id"]
        resume = driver.cli("resume", "--json")
        assert resume.exit_code == 0, resume.stderr
        sessions = resume.json()["sessions"]
        assert sessions
        place = sessions[0].get("place")
        assert place and place["chat_id"] == "1001" and place["channel_name"] == "tg"


@requires("channels.persistent_conversation", "channels.auto_resume")
def test_codex_jsonl_resume_and_session_self_heal(driver, isolated_home: Path) -> None:
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg)
        pair(driver, tg)
        tg.inject_message(chat_id=1001, text="/new codex", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "Started a new conversation" in m["text"])
        tg.inject_message(chat_id=1001, text="codex one", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "codex one" in m["text"], timeout=10)
        tg.inject_message(chat_id=1001, text="codex two", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "codex two" in m["text"], timeout=10)
        starts = start_events(isolated_home, "codex")
        assert len(starts) >= 2
        assert starts[0]["resume_id"] is None
        assert starts[1]["resume_id"] == starts[0]["session_id"]

        # Make the resumed native session fail once with "session not found".
        script_path = isolated_home / "fake-agent-script.json"
        script = json.loads(script_path.read_text())
        script["rules"] = [
            {
                "match_resume_id": starts[0]["session_id"],
                "exit_code": 1,
                "stderr": f"Error: session {starts[0]['session_id']} not found",
            }
        ]
        script_path.write_text(json.dumps(script))
        before = len(start_events(isolated_home, "codex"))
        tg.inject_message(chat_id=1001, text="codex selfheal", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "codex selfheal" in m["text"], timeout=10)
        attempts = start_events(isolated_home, "codex")[before:]
        assert len(attempts) == 2
        assert attempts[0]["resume_id"] == starts[0]["session_id"]
        assert attempts[1]["resume_id"] is None


@requires("channels.persistent_conversation", "channels.parallel_threads")
def test_dm_idle_rollover_but_parallel_thread_does_not_roll(
    driver, isolated_home: Path
) -> None:
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg, "--idle-hours", "0.0002")
        pair(driver, tg)
        tg.inject_message(chat_id=1001, text="before idle", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "before idle" in m["text"], timeout=10)
        time.sleep(1.3)
        tg.inject_message(chat_id=1001, text="after idle", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "after idle" in m["text"], timeout=10)
        starts = start_events(isolated_home)
        assert starts[1]["resume_id"] is None, starts

        tg.inject_message(chat_id=1001, text="/thread focus", user_id=1001)
        wait_until(lambda: tg.created_topics)
        topic_id = tg.created_topics[0]["message_thread_id"]
        tg.inject_message(chat_id=1001, text="thread first", user_id=1001, thread_id=topic_id)
        tg.wait_for_sent(lambda m: m["message_thread_id"] == topic_id and "thread first" in m["text"], timeout=10)
        time.sleep(1.3)
        tg.inject_message(chat_id=1001, text="thread second", user_id=1001, thread_id=topic_id)
        tg.wait_for_sent(lambda m: m["message_thread_id"] == topic_id and "thread second" in m["text"], timeout=10)
        thread_starts = [e for e in start_events(isolated_home) if e["prompt"].find("thread first") >= 0 or e["prompt"].find("thread second") >= 0]
        assert len(thread_starts) == 2
        assert thread_starts[1]["resume_id"] == thread_starts[0]["session_id"]
