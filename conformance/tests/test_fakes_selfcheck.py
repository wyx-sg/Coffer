"""Self-checks for all fake platforms, fake agents, echo bridge and SDK stub."""

from __future__ import annotations

import json
import os
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

import httpx

from fakes.http_tool_server import FakeHttpToolServer
from fakes.mcp_server import FakeHttpMcpServer
from fakes.model_provider import FakeModelProvider
from fakes.seatalk import FakeSeaTalkServer
from fakes.seatalk_sdk_stub import write_sdk_package
from fakes.server_base import json_response
from fakes.telegram import FakeTelegramServer

_CONFORMANCE_DIR = Path(__file__).resolve().parent.parent
_REPO_ROOT = _CONFORMANCE_DIR.parent
_AGENTS_DIR = _CONFORMANCE_DIR / "fakes" / "agents"


def _wait_lines(path: Path, predicate: Any, timeout: float = 6.0) -> list[dict[str, Any]]:
    deadline = time.monotonic() + timeout
    while True:
        lines: list[dict[str, Any]] = []
        if path.exists():
            for raw in path.read_text(errors="replace").splitlines():
                raw = raw.strip()
                if not raw:
                    continue
                try:
                    parsed = json.loads(raw)
                except json.JSONDecodeError:
                    continue
                if isinstance(parsed, dict):
                    lines.append(parsed)
        if predicate(lines):
            return lines
        if time.monotonic() >= deadline:
            raise TimeoutError(f"timed out waiting for lines in {path}: {lines!r}")
        time.sleep(0.05)


def test_http_tool_server_auth_and_failures() -> None:
    token = "tok-http-tool"
    with FakeHttpToolServer(expected_token=token) as srv:
        with httpx.Client(trust_env=False, timeout=5.0) as http:
            assert http.get(f"{srv.base_url}/items/42").status_code == 401
            ok = http.get(f"{srv.base_url}/items/42", headers={"Authorization": f"Bearer {token}"})
            assert ok.status_code == 200
            assert ok.json() == {"id": "42", "auth_ok": True, "method": "GET"}
            created = http.post(
                f"{srv.base_url}/items",
                headers={"Authorization": f"Bearer {token}"},
                json={"name": "widget"},
            )
            assert created.status_code == 201 and created.json()["created"] is True
            assert http.post(
                f"{srv.base_url}/fail/500",
                headers={"Authorization": f"Bearer {token}"},
                json={},
            ).status_code == 500
            api_key = http.get(f"{srv.base_url}/echo", headers={"X-Api-Key": token})
            assert api_key.status_code == 200 and api_key.json()["auth_ok"] is True
        assert srv.count("GET", "/items/42") == 2
        srv.wait_for(lambda r: r.path == "/fail/500").method == "POST"
        srv.add_route("GET", "/custom", lambda _req: json_response({"custom": True}))
        with httpx.Client(trust_env=False, timeout=5.0) as http:
            assert http.get(f"{srv.base_url}/custom").json() == {"custom": True}


def test_mcp_stdio_and_http_fakes(tmp_path: Path) -> None:
    config = {
        "tools": [
            {
                "name": "get_order",
                "description": "Fetch order",
                "inputSchema": {"type": "object"},
                "annotations": {"readOnlyHint": True},
                "behavior": {"kind": "ok", "result": {"id": "ord-1"}},
            },
            {
                "name": "update_order",
                "description": "Write order",
                "behavior": {"kind": "ok", "result": {"updated": True}},
            },
            {
                "name": "env_check",
                "description": "Check injected env",
                "behavior": {"kind": "env_check", "env_key": "MCP_TEST_TOKEN", "expected": "super-secret-token-value"},
            },
            {
                "name": "broken_tool",
                "description": "RPC error",
                "behavior": {"kind": "rpc_error", "code": -32000, "message": "upstream failure"},
            },
        ]
    }
    cfg_path = tmp_path / "mcp.json"
    cfg_path.write_text(json.dumps(config))
    log_path = tmp_path / "calls.jsonl"
    env = {
        **os.environ,
        "PYTHONPATH": str(_REPO_ROOT),
        "MCP_TEST_TOKEN": "super-secret-token-value",
    }
    proc = subprocess.Popen(
        [
            sys.executable,
            "-m",
            "conformance.fakes.mcp_server",
            "--transport",
            "stdio",
            "--config",
            str(cfg_path),
            "--log",
            str(log_path),
        ],
        cwd=_REPO_ROOT,
        env=env,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    assert proc.stdin is not None and proc.stdout is not None

    def send(payload: dict[str, Any]) -> None:
        proc.stdin.write(json.dumps(payload) + "\n")
        proc.stdin.flush()

    def read_response() -> dict[str, Any]:
        line = proc.stdout.readline()
        assert line, f"no response line; stderr={proc.stderr.read() if proc.stderr else ''}"
        return json.loads(line)

    send({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})
    init = read_response()
    assert init["id"] == 1
    assert init["result"]["protocolVersion"] == "2024-11-05"
    assert init["result"]["capabilities"]["tools"]["listChanged"] is True

    send({"jsonrpc": "2.0", "method": "notifications/initialized"})
    send({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}})
    listed = read_response()
    assert listed["id"] == 2
    by_name = {tool["name"]: tool for tool in listed["result"]["tools"]}
    assert set(by_name) == {"get_order", "update_order", "env_check", "broken_tool"}
    assert by_name["get_order"]["annotations"] == {"readOnlyHint": True}
    assert "annotations" not in by_name["update_order"]

    send({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "env_check", "arguments": {}}})
    env_resp = read_response()
    env_payload = json.loads(env_resp["result"]["content"][0]["text"])
    assert env_payload["matches"] is True

    send({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "broken_tool", "arguments": {}}})
    broken = read_response()
    assert broken["error"] == {"code": -32000, "message": "upstream failure"}

    proc.stdin.close()
    assert proc.wait(timeout=5) == 0
    raw_log = log_path.read_text()
    assert "super-secret-token-value" not in raw_log
    logged = [json.loads(line) for line in raw_log.splitlines() if line.strip()]
    call_entry = next(e for e in logged if e["method"] == "tools/call" and e["tool"] == "env_check")
    assert call_entry["pid"] == proc.pid
    assert "MCP_TEST_TOKEN" in call_entry["env_keys"]
    assert call_entry["redacted_env"]["MCP_TEST_TOKEN"] == "[REDACTED]"

    crash_cfg = tmp_path / "crash.json"
    crash_cfg.write_text(
        json.dumps({"tools": [{"name": "crash", "behavior": {"kind": "crash"}}]})
    )
    crash = subprocess.Popen(
        [
            sys.executable,
            "-m",
            "conformance.fakes.mcp_server",
            "--transport",
            "stdio",
            "--config",
            str(crash_cfg),
        ],
        cwd=_REPO_ROOT,
        env={**os.environ, "PYTHONPATH": str(_REPO_ROOT)},
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    assert crash.stdin is not None and crash.stdout is not None
    crash.stdin.write(
        json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "crash"}}) + "\n"
    )
    crash.stdin.flush()
    assert crash.wait(timeout=5) != 0
    assert crash.stdout.read() == '{"jsonrpc":'

    with FakeHttpMcpServer(config, expected_auth="Bearer mcp-token") as http_srv:
        url = f"{http_srv.base_url}/mcp"
        with httpx.Client(trust_env=False, timeout=5.0) as http:
            init_body = {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}
            assert http.post(url, json=init_body).status_code == 401
            headers = {"Authorization": "Bearer mcp-token"}
            r = http.post(url, json=init_body, headers=headers)
            assert r.status_code == 200
            session_id = r.headers.get("Mcp-Session-Id")
            assert session_id
            assert r.json()["result"]["protocolVersion"] == "2024-11-05"
            list_body = {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}
            assert http.post(url, json=list_body, headers=headers).status_code == 400
            with_session = {**headers, "Mcp-Session-Id": session_id}
            r = http.post(url, json=list_body, headers=with_session)
            assert r.status_code == 200
            tools = {t["name"]: t for t in r.json()["result"]["tools"]}
            assert "annotations" not in tools["update_order"]
            call_body = {
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {"name": "get_order", "arguments": {}},
            }
            r = http.post(url, json=call_body, headers=with_session)
            assert json.loads(r.json()["result"]["content"][0]["text"]) == {"id": "ord-1"}

    with FakeHttpMcpServer(config, sse=True, require_session_id=False) as sse_srv:
        with httpx.Client(trust_env=False, timeout=5.0) as http:
            body = {
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {"name": "get_order", "arguments": {}},
            }
            r = http.post(f"{sse_srv.base_url}/mcp", json=body)
            assert r.status_code == 200
            assert r.headers["content-type"].startswith("text/event-stream")
            assert r.text.startswith("event: message\ndata: ")
            data_line = next(line for line in r.text.splitlines() if line.startswith("data: "))
            parsed = json.loads(data_line.removeprefix("data: "))
            assert parsed["id"] == 1


def test_model_provider_fake() -> None:
    with FakeModelProvider(
        anthropic_key="ak-test", openai_key="ok-test", gemini_key="gk-test"
    ) as srv:
        base = srv.base_url
        with httpx.Client(trust_env=False, timeout=5.0) as http:
            assert http.post(f"{base}/v1/messages", json={"model": "m", "messages": []}).status_code == 401
            srv.enqueue_response(text="Hi there", chunks=["Hi ", "there"], input_tokens=7, output_tokens=3)
            non_stream = http.post(
                f"{base}/v1/messages",
                headers={"x-api-key": "ak-test"},
                json={"model": "claude-x", "messages": [], "stream": False},
            )
            assert non_stream.status_code == 200
            assert non_stream.json()["content"][0]["text"] == "Hi there"
            assert non_stream.json()["usage"]["input_tokens"] == 7

            srv.enqueue_response(
                text="SSE text", chunks=["SSE ", "text"], input_tokens=5, output_tokens=2, cache_read_tokens=4
            )
            stream = http.post(
                f"{base}/v1/messages",
                headers={"x-api-key": "ak-test"},
                json={"model": "claude-x", "messages": [], "stream": True},
            )
            assert stream.status_code == 200
            assert "event: message_start" in stream.text
            assert "event: content_block_delta" in stream.text
            assert '"cache_read_input_tokens": 4' in stream.text
            assert "event: message_stop" in stream.text

            assert http.post(
                f"{base}/v1/chat/completions",
                headers={"Authorization": "Bearer wrong"},
                json={"model": "gpt", "messages": []},
            ).status_code == 401
            srv.enqueue_response(text="OpenAI", chunks=["Open", "AI"])
            chat = http.post(
                f"{base}/v1/chat/completions",
                headers={"Authorization": "Bearer ok-test"},
                json={"model": "gpt-x", "messages": [], "stream": True},
            )
            assert chat.status_code == 200 and "data: [DONE]" in chat.text
            assert '"cached_tokens": 0' in chat.text

            models = http.get(f"{base}/v1/models", headers={"x-api-key": "ak-test"})
            assert models.status_code == 200
            assert any(m["id"] == "gpt-4o" for m in models.json()["data"])
            assert http.get(f"{base}/v1beta/models", headers={"x-goog-api-key": "bad"}).status_code == 401
            gem = http.get(f"{base}/v1beta/models", headers={"x-goog-api-key": "gk-test"})
            assert gem.status_code == 200 and gem.json()["models"][0]["name"] == "models/gemini-2.0-flash"
            srv.set_health_status(503, provider="anthropic")
            assert http.get(f"{base}/v1/models", headers={"x-api-key": "ak-test"}).status_code == 503

            srv.set_transcription_result(text="hello audio")
            boundary = "----cofferfake"
            body = (
                f"--{boundary}\r\n"
                'Content-Disposition: form-data; name="model"\r\n\r\nwhisper-1\r\n'
                f"--{boundary}\r\n"
                'Content-Disposition: form-data; name="file"; filename="a.mp3"\r\n'
                "Content-Type: audio/mpeg\r\n\r\nAUDIO\r\n"
                f"--{boundary}--\r\n"
            ).encode()
            tr = http.post(
                f"{base}/v1/audio/transcriptions",
                headers={
                    "Authorization": "Bearer ok-test",
                    "Content-Type": f"multipart/form-data; boundary={boundary}",
                },
                content=body,
            )
            assert tr.status_code == 200 and tr.json() == {"text": "hello audio"}
            srv.set_transcription_result(status=500)
            tr_fail = http.post(
                f"{base}/v1/audio/transcriptions",
                headers={
                    "Authorization": "Bearer ok-test",
                    "Content-Type": f"multipart/form-data; boundary={boundary}",
                },
                content=body,
            )
            assert tr_fail.status_code == 500


def test_telegram_fake_flows() -> None:
    with FakeTelegramServer() as tg:
        base = tg.base_url
        api = f"{base}/bot{tg.token}"
        with httpx.Client(trust_env=False, timeout=5.0) as http:
            me = http.post(f"{api}/getMe", json={}).json()
            assert me["ok"] is True and me["result"]["username"] == "coffer_test_bot"
            tg.inject_message(chat_id=42, text="hi")
            updates = http.post(f"{api}/getUpdates", json={"offset": 0, "timeout": 0}).json()
            assert len(updates["result"]) == 1
            uid = updates["result"][0]["update_id"]
            assert updates["result"][0]["message"]["text"] == "hi"
            cleared = http.post(f"{api}/getUpdates", json={"offset": uid + 1, "timeout": 0}).json()
            assert cleared["result"] == []

            sent = http.post(f"{api}/sendMessage", json={"chat_id": 42, "text": "reply"}).json()
            assert sent["ok"] is True
            tg.wait_for_sent(lambda m: m["text"] == "reply")
            http.post(
                f"{api}/editMessageText",
                json={"chat_id": 42, "message_id": sent["result"]["message_id"], "text": "edited"},
            )
            http.post(f"{api}/deleteMessage", json={"chat_id": 42, "message_id": 1})
            tg.inject_callback_query(chat_id=42, data="cmd:new")
            http.post(f"{api}/answerCallbackQuery", json={"callback_query_id": "cbq-1", "text": "ok"})
            http.post(f"{api}/sendChatAction", json={"chat_id": 42, "action": "typing"})
            http.post(f"{api}/setMessageReaction", json={"chat_id": 42, "message_id": 1, "reaction": []})
            http.post(f"{api}/setMyCommands", json={"commands": [{"command": "new"}], "scope": {"type": "all_private_chats"}})
            topic = http.post(f"{api}/createForumTopic", json={"chat_id": 42, "name": "t"}).json()
            assert topic["ok"] is True and topic["result"]["message_thread_id"] > 0

            tg.set_threaded_mode(False)
            bad_topic = http.post(f"{api}/createForumTopic", json={"chat_id": 42, "name": "t2"})
            assert bad_topic.status_code == 400 and bad_topic.json()["ok"] is False

            tg.fail_next("sendMessage", 429)
            limited = http.post(f"{api}/sendMessage", json={"chat_id": 42, "text": "again"})
            assert limited.status_code == 429
            assert http.post(f"{api}/sendMessage", json={"chat_id": 42, "text": "ok"}).status_code == 200

            tg.register_file("f1", b"PNGDATA", "a.png")
            file_info = http.post(f"{api}/getFile", json={"file_id": "f1"}).json()
            file_path = file_info["result"]["file_path"]
            download = http.get(f"{base}/file/bot{tg.token}/{file_path}")
            assert download.content == b"PNGDATA"

            tg.inject_album(chat_id=42, media_group_id="alb", items=[{"kind": "photo"}, {"kind": "photo"}])
            album = http.post(f"{api}/getUpdates", json={"offset": 0, "timeout": 0}).json()["result"]
            album_messages = [u["message"] for u in album if "message" in u and u["message"].get("media_group_id") == "alb"]
            assert len(album_messages) == 2

            tg.inject_group_message(chat_id=-100, text="@coffer_test_bot hello")
            group_updates = http.post(f"{api}/getUpdates", json={"offset": 0, "timeout": 0}).json()["result"]
            last_message = group_updates[-1]["message"]
            assert last_message["chat"]["type"] == "supergroup"
            assert last_message["entities"][0]["type"] == "mention"

        assert len(tg.edited_messages) == 1 and len(tg.deleted_messages) == 1
        assert len(tg.callback_acks) == 1 and len(tg.chat_actions) == 1
        assert len(tg.reactions) == 1 and len(tg.registered_commands) == 1
        assert len(tg.created_topics) == 1


def test_seatalk_fake_http_endpoints() -> None:
    with FakeSeaTalkServer() as st:
        base = st.base_url
        with httpx.Client(trust_env=False, timeout=5.0) as http:
            token_resp = http.post(
                f"{base}/auth/app_access_token", json={"app_id": "app-1", "app_secret": "app-secret"}
            ).json()
            assert token_resp["code"] == 0
            token = token_resp["app_access_token"]
            bad = http.post(
                f"{base}/auth/app_access_token", json={"app_id": "app-1", "app_secret": "bad-secret"}
            ).json()
            assert bad["code"] == 101
            headers = {"Authorization": f"Bearer {token}"}

            assert http.post(f"{base}/messaging/v2/single_chat", json={}).json()["code"] == 100
            sent = http.post(
                f"{base}/messaging/v2/single_chat",
                headers=headers,
                json={"employee_code": "emp-1", "message": {"tag": "text", "text": {"content": "hello"}}},
            ).json()
            assert sent["code"] == 0
            msg = st.wait_for_sent(lambda m: m.text == "hello")
            assert msg.chat_kind == "direct" and msg.employee_code == "emp-1"

            too_long = http.post(
                f"{base}/messaging/v2/single_chat",
                headers=headers,
                json={
                    "employee_code": "emp-1",
                    "message": {"tag": "text", "text": {"content": "x" * 4097}},
                },
            ).json()
            assert too_long["code"] == 102

            group = http.post(
                f"{base}/messaging/v2/group_chat",
                headers=headers,
                json={
                    "group_id": "g-team",
                    "message": {
                        "tag": "text",
                        "thread_id": "t-1",
                        "text": {"content": '<mention-tag target="seatalk://user?id=st-1"/> hi'},
                    },
                },
            ).json()
            assert group["code"] == 0
            group_msg = st.wait_for_sent(lambda m: m.chat_kind == "group")
            assert group_msg.mentions == ["st-1"] and group_msg.thread_id == "t-1"

            card = http.post(
                f"{base}/messaging/v2/group_chat",
                headers=headers,
                json={
                    "group_id": "g-team",
                    "message": {
                        "tag": "interactive_message",
                        "interactive_message": {
                            "elements": [
                                {"element_type": "description", "description": {"format": 1, "text": "Pick"}}
                            ]
                        },
                    },
                },
            ).json()
            card_id = card["message_id"]
            assert card_id in st.messages_by_id
            updated = http.post(
                f"{base}/messaging/v2/update",
                headers=headers,
                json={"message_id": card_id, "message": {"tag": "text", "text": {"content": "new"}}},
            ).json()
            assert updated["code"] == 0 and len(st.updated_cards) == 1
            st.expire_card(card_id)
            expired = http.post(
                f"{base}/messaging/v2/update",
                headers=headers,
                json={"message_id": card_id, "message": {"tag": "text", "text": {"content": "late"}}},
            ).json()
            assert expired["code"] == 102

            assert http.post(f"{base}/messaging/v2/single_chat_typing", headers=headers, json={"employee_code": "emp-1"}).json()["code"] == 0
            st.set_large_group("g-huge")
            assert http.post(f"{base}/messaging/v2/group_chat_typing", headers=headers, json={"group_id": "g-huge"}).json()["code"] == 7003

            st.inject_thread_message("group", "g-team", "t-1", text="old thread msg")
            thread = http.get(
                f"{base}/messaging/v2/group_chat/get_thread_by_thread_id",
                headers=headers,
                params={"group_id": "g-team", "thread_id": "t-1", "page_size": 100},
            ).json()
            assert thread["code"] == 0 and len(thread["thread_messages"]) == 1
            quoted = http.get(
                f"{base}/messaging/v2/get_message_by_message_id",
                headers=headers,
                params={"message_id": thread["thread_messages"][0]["message_id"]},
            ).json()
            assert quoted["code"] == 0 and quoted["text"]["content"] == "old thread msg"

            st.inject_media(chat_id="emp-1", kind="image", content=b"IMG", filename="pic.png")
            media_id = st.files and next(iter(st.files))
            download = http.get(f"{base}/messaging/v2/file/{media_id}", headers=headers)
            assert download.status_code == 200 and download.content == b"IMG"
            assert http.get(f"{base}/messaging/v2/file/{media_id}").status_code == 401

            st.fail_next("/messaging/v2/single_chat", 429)
            assert http.post(
                f"{base}/messaging/v2/single_chat",
                headers=headers,
                json={"employee_code": "emp-1", "message": {"tag": "text", "text": {"content": "x"}}},
            ).status_code == 429

            st.invalidate_current_token()
            assert http.post(
                f"{base}/messaging/v2/single_chat",
                headers=headers,
                json={"employee_code": "emp-1", "message": {"tag": "text", "text": {"content": "x"}}},
            ).json()["code"] == 100

    assert len(st.token_credentials) == 2


def _run_sdk_script(
    tmp_path: Path, control_url: str, mode: str, name: str, inject: Any
) -> tuple[subprocess.Popen[str], Path]:
    package = write_sdk_package(tmp_path / f"sdk-{name}", control_url=control_url)
    out = tmp_path / f"{name}-out.jsonl"
    script = f"""
import json, os, sys
sys.path.insert(0, os.environ["SDK_PARENT"])
out = sys.argv[1]
def log(obj):
    with open(out, "a", encoding="utf-8") as handle:
        handle.write(json.dumps(obj) + "\\n")
        handle.flush()
import seatalk_oapi_sdk as sdk
mode = sys.argv[2]
if mode == "kick":
    disp = sdk.EventDispatcher()
    disp.on_event(lambda ev: log({{"kind": "event", "data": ev.data, "callback_id": ev.callback_id}}))
    disp.on_kick(lambda env: log({{"kind": "kick_callback", "message": env.message}}))
    client = sdk.Client("app-1", "app-secret", dispatcher=disp)
    client.connect()
    log({{"kind": "connected"}})
    try:
        client.listen()
    except sdk.KickError as exc:
        log({{"kind": "kicked", "message": exc.message}})
elif mode == "drop":
    client = sdk.Client("app-1", "app-secret")
    client.connect()
    log({{"kind": "connected"}})
    try:
        client.listen()
    except sdk.WebSocketClosedError as exc:
        log({{"kind": "dropped", "code": exc.code, "reason": exc.reason}})
elif mode == "bad":
    try:
        sdk.Client("app-1", "bad-secret").connect()
    except sdk.RegisterError as exc:
        log({{"kind": "register_error", "code": exc.code}})
"""
    env = {
        **os.environ,
        "SDK_PARENT": str(package.parent),
        "FAKE_SEATALK_CONTROL_URL": control_url,
    }
    proc = subprocess.Popen(
        [sys.executable, "-c", script, str(out), mode],
        env=env,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    return proc, out


def test_seatalk_sdk_stub_control_loop(tmp_path: Path) -> None:
    with FakeSeaTalkServer() as st:
        proc, out = _run_sdk_script(tmp_path, st.base_url, "kick", "kick", None)
        st.wait_for_state(lambda: bool(st._connect_requests), description="sdk connect")
        st.inject_dm(employee_code="u-alice", text="sdk-hello")
        lines = _wait_lines(out, lambda ls: any(l.get("kind") == "event" for l in ls))
        event_line = next(l for l in lines if l.get("kind") == "event")
        assert event_line["data"]["event"]["employee_code"] == "u-alice"
        assert event_line["data"]["event"]["message"]["text"]["content"] == "sdk-hello"
        assert st.wait_for_state(
            lambda: event_line["callback_id"] in st.delivered_callback_ids,
            description="callback ack",
        )
        st.inject_kick(reason="takeover")
        lines = _wait_lines(out, lambda ls: any(l.get("kind") == "kicked" for l in ls))
        assert any(l.get("kind") == "kick_callback" and l.get("message") == "takeover" for l in lines)
        assert proc.wait(timeout=5) == 0

        proc2, out2 = _run_sdk_script(tmp_path, st.base_url, "drop", "drop", None)
        _wait_lines(out2, lambda ls: any(l.get("kind") == "connected" for l in ls))
        st.drop_connection(reason="reset")
        lines2 = _wait_lines(out2, lambda ls: any(l.get("kind") == "dropped" for l in ls))
        dropped = next(l for l in lines2 if l.get("kind") == "dropped")
        assert dropped["code"] == 1006 and dropped["reason"] == "reset"
        assert proc2.wait(timeout=5) == 0

        proc3, out3 = _run_sdk_script(tmp_path, st.base_url, "bad", "bad", None)
        _wait_lines(out3, lambda ls: any(l.get("kind") == "register_error" for l in ls))
        assert next(l for l in out3.read_text().splitlines() if l.strip())
        assert proc3.wait(timeout=5) == 0
        parsed = [json.loads(line) for line in out3.read_text().splitlines() if line.strip()]
        assert parsed[0] == {"kind": "register_error", "code": 101}


def test_echo_bridge_ndjson_roundtrip(tmp_path: Path) -> None:
    log = tmp_path / "echo.jsonl"
    script = _CONFORMANCE_DIR / "fakes" / "echo_bridge.py"
    proc = subprocess.Popen(
        [sys.executable, str(script)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        env={**os.environ, "ECHO_BRIDGE_LOG": str(log)},
        text=True,
    )
    assert proc.stdin is not None and proc.stdout is not None
    proc.stdin.write(
        json.dumps({"channel": "demo", "thread_id": "t-1", "text": "ping"}) + "\n"
    )
    proc.stdin.flush()
    line = proc.stdout.readline()
    inbound = json.loads(line)
    assert inbound == {
        "channel": "demo",
        "thread_id": "t-1",
        "sender_id": "echo",
        "text": "echo: ping",
    }
    proc.stdin.close()
    assert proc.wait(timeout=5) == 0
    assert json.loads(log.read_text().splitlines()[0])["text"] == "ping"
