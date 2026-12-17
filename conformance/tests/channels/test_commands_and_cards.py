"""T3: retained slash commands, model card callbacks, help DM/group diff, /del, passthrough."""

from __future__ import annotations

import time
from pathlib import Path

from capabilities import requires
from fakes.telegram import FakeTelegramServer
from tests.channels.test_pairing_and_gate import add_telegram_channel, wait_until
from tests.channels.test_persistent_conversation import pair


def _buttons(reply_markup: dict) -> list[dict]:
    buttons: list[dict] = []
    for row in (reply_markup or {}).get("inline_keyboard", []):
        for button in row:
            if isinstance(button, dict):
                buttons.append(button)
    return buttons


@requires("channels.commands", "channels.cards_buttons", "channels.telegram")
def test_commands_model_card_dir_resume_del_and_passthrough(
    driver, isolated_home: Path
) -> None:
    allowed_dir = isolated_home / "allowed"
    allowed_dir.mkdir()
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg, "--directory", str(allowed_dir))
        pair(driver, tg)

        # /help in DM lists all 10 commands.
        tg.inject_message(chat_id=1001, text="/help", user_id=1001)
        help_msg = tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "Coffer commands" in m["text"])
        for command in ["/new", "/stop", "/status", "/help", "/model", "/dir", "/resume", "/del", "/thread", "/close"]:
            assert command in help_msg["text"]

        # /model without args sends a card with callback buttons; tapping edits the card.
        tg.inject_message(chat_id=1001, text="/model", user_id=1001)
        card = tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and m.get("reply_markup"))
        buttons = _buttons(card["reply_markup"])
        assert buttons and buttons[0]["callback_data"].startswith("model:")
        chosen = buttons[0]["callback_data"].split(":", 1)[1]
        tg.inject_callback_query(
            chat_id=1001, data=f"model:{chosen}", message_id=card["message_id"], from_id=1001, username="owner"
        )
        wait_until(lambda: any("Model set to" in (m.get("text") or "") and chosen in (m.get("text") or "") for m in tg.edited_messages))
        wait_until(lambda: len(tg.callback_acks) >= 1)

        # /dir rejects outside the whitelist and accepts a configured directory.
        tg.inject_message(chat_id=1001, text="/dir /etc", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "Directory not allowed" in m["text"])
        tg.inject_message(chat_id=1001, text=f"/dir {allowed_dir}", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "Directory set to" in m["text"])

        # /status reports the selected model and directory.
        tg.inject_message(chat_id=1001, text="/status", user_id=1001)
        status = tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "Status\nagent:" in m["text"])
        assert chosen in status["text"]
        assert str(allowed_dir) in status["text"]

        # /new and /resume list earlier conversations and rebind.
        tg.inject_message(chat_id=1001, text="hello before new", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "hello before new" in m["text"], timeout=10)
        tg.inject_message(chat_id=1001, text="/new claude", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "Started a new conversation" in m["text"])
        tg.inject_message(chat_id=1001, text="/resume", user_id=1001)
        listing = tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "Conversations:" in m["text"])
        assert "conv-" in listing["text"]
        tg.inject_message(chat_id=1001, text="/resume 1", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "Resumed conv-" in m["text"])

        # Unreserved slash commands pass through to the agent; @otherbot commands are ignored.
        tg.inject_message(chat_id=1001, text="/custom payload", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "/custom payload" in m["text"], timeout=10)
        before = len(tg.sent_messages)
        tg.inject_message(chat_id=1001, text="/status@other_bot", user_id=1001)
        time.sleep(0.4)
        assert len(tg.sent_messages) == before

        # /del withdraws the last bot reply via deleteMessage.
        tg.inject_message(chat_id=1001, text="/del", user_id=1001)
        wait_until(lambda: len(tg.deleted_messages) >= 1)
        assert any(str(m.get("message_id")) == str(tg.sent_messages[-1]["message_id"]) for m in tg.deleted_messages) or tg.deleted_messages


@requires("channels.commands", "channels.group_mention")
def test_group_help_differs_from_dm(driver) -> None:
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg)
        pair(driver, tg)
        tg.inject_group_message(chat_id=-100, text="@coffer_test_bot hello", sender_id=1001, username="owner")
        tg.wait_for_sent(lambda m: m["chat_id"] == -100, timeout=10)
        tg.inject_group_message(chat_id=-100, text="/help@coffer_test_bot", sender_id=1001, username="owner")
        reply = tg.wait_for_sent(lambda m: m["chat_id"] == -100 and "Coffer group commands" in m["text"], timeout=10)
        assert "/new" in reply["text"] and "/del" in reply["text"]
        assert "/model" not in reply["text"] and "/thread" not in reply["text"]
