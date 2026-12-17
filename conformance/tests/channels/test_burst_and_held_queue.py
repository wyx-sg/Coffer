"""T5: burst coalescing, FIFO queue limit and /stop held queue buttons."""

from __future__ import annotations

import json
import time
from pathlib import Path

from capabilities import requires
from fakes.telegram import FakeTelegramServer
from tests.channels.test_commands_and_cards import _buttons
from tests.channels.test_pairing_and_gate import add_telegram_channel, wait_until
from tests.channels.test_persistent_conversation import pair, start_events


@requires("channels.coalescing", "channels.telegram")
def test_burst_merges_text_messages_into_one_turn(driver, isolated_home: Path) -> None:
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg, "--wait-text", "0.25")
        pair(driver, tg)
        tg.inject_message(chat_id=1001, text="part one", user_id=1001)
        tg.inject_message(chat_id=1001, text="part two", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "part two" in m["text"], timeout=10)
        time.sleep(0.4)
        starts = start_events(isolated_home)
        assert len(starts) == 1, starts
        prompt = starts[0]["prompt"]
        assert "[User message 1/2]" in prompt and "[User message 2/2]" in prompt
        assert "part one" in prompt and "part two" in prompt


@requires("channels.held_queue", "channels.telegram")
def test_running_queue_fifo_limit_and_busy_reply(driver, isolated_home: Path) -> None:
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg)
        pair(driver, tg)
        script_path = isolated_home / "fake-agent-script.json"
        script = json.loads(script_path.read_text())
        script["rules"] = [
            {"match_prompt_contains": "slow first", "reply": "slow done", "sleep_before_finish_s": 1.2}
        ]
        script_path.write_text(json.dumps(script))
        tg.inject_message(chat_id=1001, text="slow first", user_id=1001)
        wait_until(lambda: any("slow first" in e["prompt"] for e in start_events(isolated_home)), timeout=8)
        for idx in range(11):
            tg.inject_message(chat_id=1001, text=f"queued-{idx}", user_id=1001)
        busy = tg.wait_for_sent(
            lambda m: m["chat_id"] == 1001 and "Too many pending" in m["text"], timeout=8
        )
        assert "Too many pending" in busy["text"]
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "queued-9" in m["text"], timeout=20)
        starts = [e for e in start_events(isolated_home) if "queued-" in e["prompt"]]
        order = [e["prompt"].split("queued-", 1)[1][0] for e in starts]
        assert order == [str(i) for i in range(10)], order


@requires("channels.held_queue", "channels.cards_buttons")
def test_stop_moves_queue_to_held_and_buttons_continue_or_discard(
    driver, isolated_home: Path
) -> None:
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg)
        pair(driver, tg)
        script_path = isolated_home / "fake-agent-script.json"
        script = json.loads(script_path.read_text())
        script["rules"] = [
            {"match_prompt_contains": "long stop", "reply": "late reply", "sleep_before_finish_s": 8}
        ]
        script_path.write_text(json.dumps(script))

        def stop_with_held(held_text: str):
            baseline_long = sum(
                1 for e in start_events(isolated_home) if "long stop task" in e["prompt"]
            )
            tg.inject_message(chat_id=1001, text="long stop task", user_id=1001)
            wait_until(
                lambda: sum(
                    1 for e in start_events(isolated_home) if "long stop task" in e["prompt"]
                )
                > baseline_long,
                timeout=8,
            )
            before_held = len(start_events(isolated_home))
            tg.inject_message(chat_id=1001, text=held_text, user_id=1001)
            time.sleep(0.25)
            tg.inject_message(chat_id=1001, text="/stop", user_id=1001)
            stop = tg.wait_for_sent(
                lambda m: m["chat_id"] == 1001 and "Stopped." in m["text"] and m.get("reply_markup"),
                timeout=8,
            )
            assert len(start_events(isolated_home)) == before_held
            return stop, _buttons(stop["reply_markup"])

        # Discard path.
        stop, buttons = stop_with_held("held discard me")
        by_label = {b["text"]: b["callback_data"] for b in buttons}
        assert "▶ Continue" in by_label and "Discard" in by_label
        discard_data = by_label["Discard"]
        assert discard_data.startswith("held:drop:")
        tg.inject_callback_query(
            chat_id=1001, data=discard_data, message_id=stop["message_id"], from_id=1001
        )
        wait_until(lambda: any("Discarded" in (m.get("text") or "") for m in tg.edited_messages))
        time.sleep(0.3)
        assert not any("held discard me" in e["prompt"] for e in start_events(isolated_home))
        assert not any("late reply" in (m.get("text") or "") for m in tg.sent_messages)

        # Continue path + forged cross-thread button rejected.
        stop2, buttons2 = stop_with_held("held continue me")
        by_label2 = {b["text"]: b["callback_data"] for b in buttons2}
        go_data = by_label2["▶ Continue"]
        assert go_data.startswith("held:go:")
        tg.inject_callback_query(
            chat_id=1001, data=go_data, message_id=stop2["message_id"], from_id=1001, thread_id=999
        )
        tg.wait_for_sent(
            lambda m: m.get("message_thread_id") == 999 and "does not belong" in m["text"], timeout=8
        )
        assert not any("held continue me" in e["prompt"] for e in start_events(isolated_home))

        tg.inject_callback_query(
            chat_id=1001, data=go_data, message_id=stop2["message_id"], from_id=1001
        )
        tg.wait_for_sent(
            lambda m: m["chat_id"] == 1001 and "held continue me" in m["text"], timeout=10
        )
        wait_until(lambda: any("Continuing" in (m.get("text") or "") for m in tg.edited_messages))
        assert not any("late reply" in (m.get("text") or "") for m in tg.sent_messages)

        tg.inject_message(chat_id=1001, text="/stop", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "Nothing is running" in m["text"])
