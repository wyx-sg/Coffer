"""T8: SeaTalk full transport, token refresh, cards, typing 7003, health states."""

from __future__ import annotations

import json
import time
from pathlib import Path

from capabilities import requires
from fakes.seatalk import FakeSeaTalkServer
from fakes.seatalk_sdk_stub import write_sdk_package
from fakes.telegram import FakeTelegramServer
from tests.channels.seatalk_helpers import add_seatalk_channel, pair_seatalk
from tests.channels.test_pairing_and_gate import add_telegram_channel, wait_until
from tests.channels.test_persistent_conversation import pair, start_events


@requires("channels.seatalk", "channels.telegram")
def test_seatalk_dm_pairing_reply_card_update_token_refresh(
    driver, isolated_home: Path
) -> None:
    with FakeSeaTalkServer() as st:
        add_seatalk_channel(driver, st, isolated_home)
        pair_seatalk(driver, st)
        st.inject_dm(employee_code="emp-1", text="hello seatalk")
        reply = st.wait_for_sent(lambda m: "hello seatalk" in m.text, timeout=10)
        assert reply.chat_kind == "direct" and reply.employee_code == "emp-1"
        log = isolated_home / "fake-agent.jsonl"
        events = [json.loads(line) for line in log.read_text().splitlines() if line.strip()]
        assert any("hello seatalk" in e.get("prompt", "") for e in events if e.get("event") == "start")

        # /model sends an interactive card; callback tap updates the card in place.
        st.inject_dm(employee_code="emp-1", text="/model")
        card = st.wait_for_sent(lambda m: m.raw_message.get("tag") == "interactive_message", timeout=10)
        elements = card.raw_message["interactive_message"]["elements"]
        button = next(
            b
            for el in elements
            if el.get("element_type") == "button_group"
            for b in el["button_group"]
        )
        st.inject_button_callback(
            chat_id="emp-1", message_id=card.message_id, callback_value=button["value"], thread_id=""
        )
        wait_until(lambda: any(entry["message_id"] == card.message_id for entry in st.updated_cards), timeout=8)

        # Expired card (7-day code 102) falls back to sending a fresh message.
        st.expire_card(card.message_id)
        before = len(st.sent_messages)
        st.inject_button_callback(
            chat_id="emp-1", message_id=card.message_id, callback_value=button["value"], thread_id=""
        )
        wait_until(lambda: len(st.sent_messages) > before, timeout=8)

        # Token invalidated (code 100) is refreshed automatically.
        tokens_before = len(st.token_credentials)
        st.invalidate_current_token()
        st.inject_dm(employee_code="emp-1", text="after refresh")
        st.wait_for_sent(lambda m: "after refresh" in m.text, timeout=10)
        assert len(st.token_credentials) > tokens_before


@requires("channels.seatalk", "channels.group_mention", "channels.health")
def test_seatalk_group_typing_7003_and_kick_health(driver, isolated_home: Path) -> None:
    with FakeSeaTalkServer() as st:
        add_seatalk_channel(driver, st, isolated_home)
        pair_seatalk(driver, st)
        st.set_large_group("g-team")
        st.inject_group_message(group_id="g-team", sender_id="emp-1", text="@Bot group hi", thread_id="t-1")
        reply = st.wait_for_sent(lambda m: m.chat_kind == "group" and "group hi" in m.text, timeout=10)
        assert reply.group_id == "g-team" and reply.thread_id == "t-1"
        assert "st-emp-1" in reply.mentions or "<mention-tag" in reply.raw_message.get("text", {}).get("content", "")
        wait_until(lambda: any(ev.get("group_id") == "g-team" for ev in st.typing_events), timeout=5)

        st.inject_kick("another connection registered")
        wait_until(
            lambda: driver.cli("channel", "status", "st", "--json").json()["health_state"] == "kicked",
            timeout=8,
        )
        status = driver.cli("channel", "status", "st", "--json").json()
        assert status["health_state"] == "kicked"
        assert status["attention"]
        assert "kicked" in status["attention"][0]["hint"].lower() or "reconnect" in status["attention"][0]["hint"].lower()
        overall = driver.cli("status", "--json").json()
        assert any(item["channel_name"] == "st" for item in overall["channel_attention"])


@requires("channels.seatalk", "channels.health")
def test_seatalk_sdk_missing_and_rejected_health(driver, isolated_home: Path) -> None:
    with FakeSeaTalkServer() as st:
        empty_sdk = isolated_home / "empty-sdk"
        empty_sdk.mkdir()
        add_seatalk_channel(
            driver, st, isolated_home, name="st-missing", sdk_dir=empty_sdk, expect_connected=False
        )
        wait_until(
            lambda: driver.cli("channel", "status", "st-missing", "--json").json()["health_state"]
            == "sdk_missing",
            timeout=10,
        )
        add_seatalk_channel(
            driver,
            st,
            isolated_home,
            name="st-bad",
            secret_value="bad-secret",
            expect_connected=False,
        )
        wait_until(
            lambda: driver.cli("channel", "status", "st-bad", "--json").json()["health_state"]
            == "rejected",
            timeout=10,
        )
        missing = driver.cli("channel", "status", "st-missing", "--json").json()
        assert any("SDK" in d or "seatalk_oapi_sdk" in d for d in missing["diagnostics"]) or "SDK" in missing["health_detail"]


@requires("channels.health", "channels.telegram")
def test_telegram_401_rejected_health(driver) -> None:
    with FakeTelegramServer() as tg:
        tg.fail_next("getMe", 401, {"ok": False, "error_code": 401, "description": "Unauthorized"})
        add_telegram_channel(driver, tg, expect_connected=False)
        wait_until(
            lambda: driver.cli("channel", "status", "tg", "--json").json()["health_state"] == "rejected",
            timeout=8,
        )
        detail = driver.cli("channel", "status", "tg", "--json").json()["health_detail"]
        assert "401" in detail or "rejected" in detail.lower()
