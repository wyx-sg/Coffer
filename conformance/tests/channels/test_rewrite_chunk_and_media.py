"""T7: reply styles, single rewrite, chunking/folding, MEDIA delivery and voice transcription."""

from __future__ import annotations

import json
import time
from pathlib import Path

from capabilities import requires
from fakes.model_provider import FakeModelProvider
from fakes.seatalk import FakeSeaTalkServer
from fakes.telegram import FakeTelegramServer
from tests.channels.seatalk_helpers import add_seatalk_channel, pair_seatalk
from tests.channels.test_pairing_and_gate import add_telegram_channel, wait_until
from tests.channels.test_persistent_conversation import pair, start_events


def _set_rules(home: Path, rules: list[dict]) -> None:
    path = home / "fake-agent-script.json"
    script = json.loads(path.read_text())
    script["rules"] = rules
    path.write_text(json.dumps(script))


@requires("channels.reply_rewrite_chunk", "channels.media_voice", "channels.telegram")
def test_style_rewrite_preserves_media_and_does_not_loop(
    driver, isolated_home: Path
) -> None:
    outbound_dir = driver.vault().parent / "local" / "outbound"
    outbound_dir.mkdir(parents=True, exist_ok=True)
    pic = outbound_dir / "pic.png"
    pic.write_bytes(b"PNGDATA")
    long_reply = "\n".join(f"line {i}" for i in range(1, 26)) + f"\nMEDIA:{pic} | screenshot"
    with FakeTelegramServer() as tg:
        add_telegram_channel(
            driver,
            tg,
            "--direct-reply-style",
            "DIRECT_STYLE_MARKER",
            "--group-reply-style",
            "GROUP_STYLE_MARKER",
        )
        pair(driver, tg)
        _set_rules(
            isolated_home,
            [
                {"match_prompt_contains": "[Axrel]", "reply": "short rewritten"},
                {"match_prompt_contains": "long reply please", "reply": long_reply},
            ],
        )
        tg.inject_message(chat_id=1001, text="long reply please", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "short rewritten" in m["text"], timeout=10)
        starts = start_events(isolated_home)
        assert len(starts) == 2, starts
        assert "DIRECT_STYLE_MARKER" in starts[0]["prompt"]
        assert "GROUP_STYLE_MARKER" not in starts[0]["prompt"]
        assert "[Axrel]" in starts[1]["prompt"]
        assert not any("line 25" in (m.get("text") or "") for m in tg.sent_messages)
        wait_until(lambda: any(u["filename"] == "pic.png" for u in tg.uploads), timeout=8)
        uploads = [u for u in tg.uploads if u["filename"] == "pic.png"]
        assert len(uploads) == 1 and uploads[0]["method"] == "sendPhoto"

        # Group turns use the group reply style.
        _set_rules(isolated_home, [])
        tg.inject_group_message(chat_id=-100, text="@axrel_test_bot group style please", sender_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == -100, timeout=10)
        group_prompt = start_events(isolated_home)[-1]["prompt"]
        assert "GROUP_STYLE_MARKER" in group_prompt
        assert "DIRECT_STYLE_MARKER" not in group_prompt


@requires("channels.reply_rewrite_chunk", "channels.telegram")
def test_no_rewrite_when_queue_not_empty(driver, isolated_home: Path) -> None:
    long_reply = "\n".join(f"line {i}" for i in range(1, 26))
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg)
        pair(driver, tg)
        _set_rules(
            isolated_home,
            [
                {
                    "match_prompt_contains": "long queue first",
                    "reply": long_reply,
                    "sleep_before_finish_s": 0.6,
                }
            ],
        )
        tg.inject_message(chat_id=1001, text="long queue first", user_id=1001)
        wait_until(lambda: any("long queue first" in e["prompt"] for e in start_events(isolated_home)), timeout=8)
        tg.inject_message(chat_id=1001, text="queued during long", user_id=1001)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "line 25" in m["text"], timeout=10)
        tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "queued during long" in m["text"], timeout=10)
        assert not any("[Axrel]" in e["prompt"] for e in start_events(isolated_home))


@requires("channels.reply_rewrite_chunk", "channels.telegram")
def test_telegram_details_folding_and_4000_split(driver, isolated_home: Path) -> None:
    with FakeTelegramServer() as tg:
        add_telegram_channel(driver, tg)
        pair(driver, tg)
        _set_rules(
            isolated_home,
            [
                {"match_prompt_contains": "details short", "reply": "intro\n## Details\n`secret detail`\n"},
                {"match_prompt_contains": "long details", "reply": "## Details\n" + "x" * 9000},
            ],
        )
        tg.inject_message(chat_id=1001, text="details short", user_id=1001)
        reply = tg.wait_for_sent(
            lambda m: m["chat_id"] == 1001 and "<blockquote expandable>" in (m.get("text") or ""),
            timeout=10,
        )
        assert "<b>Details</b>" in reply["text"] and "<code>secret detail</code>" in reply["text"]

        before = len(tg.sent_messages)
        tg.inject_message(chat_id=1001, text="long details", user_id=1001)
        wait_until(lambda: len(tg.sent_messages) >= before + 3, timeout=10)
        new_messages = tg.sent_messages[before:]
        assert len(new_messages) >= 3
        assert all(len(m["text"]) <= 4000 for m in new_messages)
        assert new_messages[1]["text"].startswith("(2/")
        assert new_messages[0]["text"].startswith("<b>Details</b>")


@requires("channels.media_voice", "channels.telegram")
def test_inbound_media_relative_path_guard_and_voice_transcription(
    driver, isolated_home: Path
) -> None:
    with FakeModelProvider(openai_key="test-openai-key") as provider:
        provider.set_transcription_result(text="transcribed voice words")
        with FakeTelegramServer() as tg:
            add_telegram_channel(
                driver,
                tg,
                "--transcribe-provider",
                "p1",
                "--transcribe-model",
                "whisper-1",
            )
            secret = driver.cli(
                "secret", "set", "openai-key", "--stdin", "--json", stdin="test-openai-key"
            )
            assert secret.exit_code == 0, secret.stderr
            added = driver.cli(
                "provider", "add",
                "--name", "p1", "--kind", "openai",
                "--base-url", provider.base_url,
                "--secret", "openai-key", "--secret-value", "test-openai-key",
                "--model", "whisper-1", "--json",
            )
            assert added.exit_code == 0, added.stderr
            from tests.helpers import approve_pending_bindings

            assert approve_pending_bindings(driver, secret="openai-key")
            providers_toml = (driver.vault() / "providers.toml").read_text()
            assert 'secret = "secret://openai-key"' in providers_toml
            pair(driver, tg)

            tg.register_file("photo-1", b"IMGDATA", "photo.jpg")
            tg.inject_photo(chat_id=1001, file_id="photo-1", caption="look at this")
            photo_reply = tg.wait_for_sent(
                lambda m: m["chat_id"] == 1001 and "Attachments" in (m.get("text") or ""), timeout=10
            )
            prompt = start_events(isolated_home)[-1]["prompt"]
            assert "photo.jpg" in prompt and "local/media" in prompt
            assert (isolated_home / ".axrel-v2" / "local" / "media").exists()
            assert photo_reply

            tg.register_file("voice-1", b"OGGDATA", "voice.ogg")
            tg.inject_voice(chat_id=1001, file_id="voice-1")
            tg.wait_for_sent(
                lambda m: m["chat_id"] == 1001 and "transcribed voice words" in m["text"], timeout=10
            )
            provider.wait_for(lambda r: r.path == "/v1/audio/transcriptions")
            assert b"whisper-1" in provider.requests[-1].body_bytes
            assert "transcribed voice words" in start_events(isolated_home)[-1]["prompt"]

            _set_rules(
                isolated_home,
                [{"match_prompt_contains": "relative media", "reply": "body text\nMEDIA:relative.png"}],
            )
            uploads_before = len(tg.uploads)
            tg.inject_message(chat_id=1001, text="relative media", user_id=1001)
            rel = tg.wait_for_sent(lambda m: m["chat_id"] == 1001 and "body text" in m["text"], timeout=10)
            assert "MEDIA:relative.png" in rel["text"]
            time.sleep(0.2)
            assert len(tg.uploads) == uploads_before


@requires("channels.media_voice", "channels.telegram")
def test_voice_without_transcription_config_passes_attachment(driver, isolated_home: Path) -> None:
    with FakeModelProvider(openai_key="test-openai-key") as provider:
        with FakeTelegramServer() as tg:
            add_telegram_channel(driver, tg)
            pair(driver, tg)
            tg.register_file("voice-2", b"OGGDATA", "voice.ogg")
            tg.inject_voice(chat_id=1001, file_id="voice-2")
            tg.wait_for_sent(
                lambda m: m["chat_id"] == 1001 and "voice.ogg" in (m.get("text") or ""), timeout=10
            )
            assert provider.requests == []
            assert "voice.ogg" in start_events(isolated_home)[-1]["prompt"]


@requires("channels.reply_rewrite_chunk", "channels.seatalk")
def test_seatalk_utf8_byte_split_and_numbering(driver, isolated_home: Path) -> None:
    with FakeSeaTalkServer() as st:
        add_seatalk_channel(driver, st, isolated_home)
        pair_seatalk(driver, st)
        _set_rules(
            isolated_home,
            [{"match_prompt_contains": "cjk details", "reply": "## Details\n" + "汉" * 2000}],
        )
        before = len(st.sent_messages)
        st.inject_dm(employee_code="emp-1", text="cjk details")
        wait_until(lambda: len(st.sent_messages) >= before + 2, timeout=10)
        contents = [m.raw_message["text"]["content"] for m in st.sent_messages[before:]]
        assert all(len(c.encode("utf-8")) <= 3900 for c in contents)
        assert contents[1].startswith("(2/")
