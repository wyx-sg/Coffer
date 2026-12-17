"""T4: parallel DM threads, close/resume and Telegram Forum Topic errors."""

from __future__ import annotations

import json
from pathlib import Path

from capabilities import requires
from fakes.telegram import FakeTelegramServer
from tests.channels.test_pairing_and_gate import add_telegram_channel, wait_until
from tests.channels.test_persistent_conversation import pair


@requires("channels.parallel_threads", "channels.telegram")
def test_parallel_threads_isolate_close_resume_and_never_reuse_ordinals(
    driver, isolated_home: Path
) -> None:
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg)
        pair(driver, tg)
        tg.inject_message(chat_id=1001, text="/thread deploy", user_id=1001)
        wait_until(lambda: tg.created_topics)
        assert tg.created_topics[0]["name"] == "🧵#1 deploy"
        topic_id = tg.created_topics[0]["message_thread_id"]

        # Main DM and topic sessions stay isolated.
        tg.inject_message(chat_id=1001, text="main msg", user_id=1001)
        main_reply = tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "main msg" in m["text"], timeout=10)
        assert main_reply.get("message_thread_id") is None
        tg.inject_message(chat_id=1001, text="topic msg", user_id=1001, thread_id=topic_id)
        topic_reply = tg.wait_for_sent(
            lambda m: m.get("message_thread_id") == topic_id and "topic msg" in m["text"], timeout=10
        )
        assert topic_reply["message_thread_id"] == topic_id

        # /close blocks further messages until /resume reopens the thread.
        tg.inject_message(chat_id=1001, text="/close", user_id=1001, thread_id=topic_id)
        tg.wait_for_sent(
            lambda m: m.get("message_thread_id") == topic_id and "Thread closed" in m["text"], timeout=10
        )
        log_path = isolated_home / "fake-agent.jsonl"
        before_starts = sum(1 for line in log_path.read_text().splitlines() if '"event": "start"' in line)
        tg.inject_message(chat_id=1001, text="after close", user_id=1001, thread_id=topic_id)
        tg.wait_for_sent(
            lambda m: m.get("message_thread_id") == topic_id and "closed" in m["text"], timeout=10
        )
        after_starts = sum(1 for line in log_path.read_text().splitlines() if '"event": "start"' in line)
        assert after_starts == before_starts

        tg.inject_message(chat_id=1001, text="/resume", user_id=1001, thread_id=topic_id)
        tg.wait_for_sent(
            lambda m: m.get("message_thread_id") == topic_id and "Thread resumed" in m["text"], timeout=10
        )
        tg.inject_message(chat_id=1001, text="reopened", user_id=1001, thread_id=topic_id)
        tg.wait_for_sent(
            lambda m: m.get("message_thread_id") == topic_id and "reopened" in m["text"], timeout=10
        )

        # A second /thread never reuses ordinal 1.
        tg.inject_message(chat_id=1001, text="/thread second", user_id=1001)
        wait_until(lambda: len(tg.created_topics) >= 2)
        assert tg.created_topics[1]["name"] == "🧵#2 second"

        # Without BotFather Threaded Mode, createForumTopic failure is reported.
        tg.set_threaded_mode(False)
        tg.inject_message(chat_id=1001, text="/thread nope", user_id=1001)
        err = tg.wait_for_sent(
            lambda m: m["chat_id"] == 1001 and ("Threaded Mode" in m["text"] or "createForumTopic" in m["text"]),
            timeout=10,
        )
        assert "🚫" in err["text"]
        assert len(tg.created_topics) == 2
