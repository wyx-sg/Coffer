"""T1: pairing, owner gate, group mention/others_can_ask, people and audit."""

from __future__ import annotations

import time
from pathlib import Path

from capabilities import requires
from fakes.telegram import FakeTelegramServer


def wait_until(predicate, timeout: float = 8.0, interval: float = 0.1):
    deadline = time.monotonic() + timeout
    last = None
    while time.monotonic() < deadline:
        last = predicate()
        if last:
            return last
        time.sleep(interval)
    raise AssertionError(f"condition not met within {timeout}s; last={last!r}")


def add_telegram_channel(driver, fake: FakeTelegramServer, *extra: str, expect_connected: bool = True) -> None:
    secret = driver.cli("secret", "set", "tg-token", "--stdin", "--json", stdin=fake.token)
    assert secret.exit_code == 0, secret.stderr
    args = [
        "channel", "add", "tg",
        "--type", "telegram",
        "--agent", "claude",
        "--bot-token-secret", "secret://tg-token",
        "--api-base-url", fake.base_url,
    ]
    if "--wait-text" not in extra:
        args += ["--wait-text", "0"]
    if "--wait-forward" not in extra:
        args += ["--wait-forward", "0"]
    args += [*extra, "--json"]
    added = driver.cli(*args)
    assert added.exit_code == 0, added.stderr
    if expect_connected:
        wait_until(
            lambda: driver.cli("channel", "status", "tg", "--json").json()["health_state"]
            == "connected"
        )


@requires("channels.pairing", "channels.owner_gate", "channels.telegram", "channels.people_places")
def test_pairing_owner_gate_and_notify(driver, isolated_home: Path) -> None:
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg)
        # Unpaired DM sender is rejected and never reaches the agent.
        tg.inject_message(chat_id=999, text="hello?", user_id=999, username="stranger")
        msg = tg.wait_for_sent(lambda m: m["chat_id"] == 999)
        assert "Not paired" in msg["text"]

        pair = driver.cli("channel", "pair", "tg", "--json")
        assert pair.exit_code == 0, pair.stderr
        code = pair.json()["code"]
        assert len(code) == 8
        tg.inject_message(chat_id=1001, text=f"/start {code}", user_id=1001, username="owner")
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "Paired" in m["text"])

        status = driver.cli("channel", "status", "tg", "--json").json()
        assert any(p["sender_id"] == "1001" for p in status["people"])

        tg.inject_message(chat_id=1001, text="hello owner", user_id=1001, username="owner")
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "Echo:" in m["text"], timeout=10)
        # Notify CLI pushes to the paired owner's DM only.
        notify = driver.cli("channel", "notify", "--text", "done now", "--title", "Job", "--key", "k1", "--json")
        assert notify.exit_code == 0, notify.stderr
        assert notify.json()["sent"] is True
        tg.wait_for_sent(lambda m: "done now" in (m.get("text") or "") and "Job" in (m.get("text") or ""))


@requires("channels.pairing", "channels.owner_gate")
def test_pairing_code_burns_after_ten_failures(driver) -> None:
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg)
        code = driver.cli("channel", "pair", "tg", "--json").json()["code"]
        for idx in range(10):
            tg.inject_message(chat_id=2002, text=f"/start WRONG{idx}", user_id=2002, username="bob")
            wait_until(lambda idx=idx: any(
                m["chat_id"] == 2002 and "Pairing failed" in m["text"]
                for m in tg.sent_messages
            ))
        tg.inject_message(chat_id=2002, text=f"/start {code}", user_id=2002, username="bob")
        wait_until(lambda: len([m for m in tg.sent_messages if m["chat_id"] == 2002]) >= 11)
        assert not any("Paired" in m["text"] for m in tg.sent_messages if m["chat_id"] == 2002)
        status = driver.cli("channel", "status", "tg", "--json").json()
        assert all(p["sender_id"] != "2002" for p in status["people"])


@requires("channels.group_mention", "channels.owner_gate", "channels.people_places")
def test_group_mention_others_can_ask_and_unpair(driver) -> None:
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg, "--others-can-ask")
        code = driver.cli("channel", "pair", "tg", "--json").json()["code"]
        tg.inject_message(chat_id=1001, text=f"/start {code}", user_id=1001, username="owner")
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "Paired" in m["text"])

        # Group mention by owner registers the group; plain group noise is ignored.
        tg.inject_group_message(chat_id=-100, text="no mention", sender_id=1001, username="owner")
        time.sleep(0.3)
        assert not tg.sent_messages or all(m["chat_id"] != -100 for m in tg.sent_messages)
        tg.inject_group_message(chat_id=-100, text="@coffer_test_bot hello group", sender_id=1001, username="owner")
        reply = tg.wait_for_sent(lambda m: m["chat_id"] == -100, timeout=10)
        assert "tg://user?id=1001" in reply["text"] or "@owner" in reply["text"]

        # Non-owner in a known group is read-only; origin says not an owner.
        tg.inject_group_message(chat_id=-100, text="@coffer_test_bot read only q", sender_id=3003, username="carol")
        reply = tg.wait_for_sent(lambda m: m["chat_id"] == -100 and "tg://user?id=3003" in m["text"], timeout=10)
        assert "tg://user?id=3003" in reply["text"] or "@carol" in reply["text"]
        log_path = Path(driver._env["HOME"]) / "fake-agent.jsonl"
        events = [line for line in log_path.read_text().splitlines() if line.strip()]
        assert any("asker: not an owner (read-only)" in line for line in events)

        # Non-owner command in a group is rejected explicitly.
        tg.inject_group_message(chat_id=-100, text="/new@coffer_test_bot", sender_id=3003, username="carol")
        tg.wait_for_sent(lambda m: m["chat_id"] == -100 and "Commands are for" in m["text"])

        # Unpairing the owner removes group access as well.
        unpair = driver.cli("channel", "unpair", "tg", "1001", "--json")
        assert unpair.exit_code == 0, unpair.stderr
        before = len(tg.sent_messages)
        tg.inject_group_message(chat_id=-100, text="@coffer_test_bot still here?", sender_id=3003, username="carol")
        time.sleep(0.4)
        assert len(tg.sent_messages) == before
