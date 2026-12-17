"""Self-checks for the fake `claude` and `codex` agent executables."""

from __future__ import annotations

import json
import os
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

_CONFORMANCE_DIR = Path(__file__).resolve().parent.parent
_AGENTS_DIR = _CONFORMANCE_DIR / "fakes" / "agents"


def _env(tmp_path: Path, script: dict[str, Any] | None = None) -> tuple[dict[str, str], Path, Path]:
    log_path = tmp_path / "fake-agent.jsonl"
    script_path = tmp_path / "fake-agent-script.json"
    script_path.write_text(
        json.dumps(
            script
            or {
                "rules": [],
                "default": {"reply": "Echo: {prompt}", "session_id_prefix": "fake-sess"},
            }
        )
    )
    env = {
        **os.environ,
        "PATH": f"{_AGENTS_DIR}{os.pathsep}{os.environ.get('PATH', '')}",
        "HOME": str(tmp_path),
        "FAKE_AGENT_LOG": str(log_path),
        "FAKE_AGENT_SCRIPT": str(script_path),
        "FAKE_AGENT_REDACT_VALUES": json.dumps(["s3cr3t-value"]),
        "ANTHROPIC_API_KEY": "sk-super-secret-anthropic-key-123456",
        "OPENAI_API_KEY": "plain-secret-value",
    }
    return env, log_path, script_path


def _log_events(log_path: Path) -> list[dict[str, Any]]:
    if not log_path.exists():
        return []
    return [json.loads(line) for line in log_path.read_text().splitlines() if line.strip()]


def test_claude_single_stream_resume_and_redaction(tmp_path: Path) -> None:
    env, log_path, _ = _env(
        tmp_path,
        {
            "rules": [
                {"match_resume_id": "sess-42", "session_id": "sess-42", "reply": "Resumed session"},
                {"match_prompt_contains": "stream", "session_id": "sess-stream", "chunks": ["A", "B"]},
            ],
            "default": {"reply": "Echo: {prompt}", "session_id_prefix": "fake-sess"},
        },
    )
    single = subprocess.run(
        ["claude", "-p", "hello s3cr3t-value", "--output-format", "json"],
        env=env,
        capture_output=True,
        text=True,
        timeout=10,
        check=True,
    )
    parsed = json.loads(single.stdout)
    assert parsed["type"] == "result" and parsed["subtype"] == "success"
    assert parsed["result"] == "Echo: hello s3cr3t-value"
    assert parsed["session_id"].startswith("fake-sess-")

    resumed = subprocess.run(
        ["claude", "-p", "again", "--output-format", "json", "--resume", "sess-42", "--model", "sonnet"],
        env=env,
        capture_output=True,
        text=True,
        timeout=10,
        check=True,
    )
    resumed_json = json.loads(resumed.stdout)
    assert resumed_json["session_id"] == "sess-42"
    assert resumed_json["result"] == "Resumed session"

    streamed = subprocess.run(
        ["claude", "-p", "stream please", "--output-format", "stream-json"],
        env=env,
        capture_output=True,
        text=True,
        timeout=10,
        check=True,
    )
    frames = [json.loads(line) for line in streamed.stdout.splitlines() if line.strip()]
    assert frames[0]["type"] == "system" and frames[0]["subtype"] == "init"
    assert frames[0]["session_id"] == "sess-stream"
    assistant_texts = [
        frame["message"]["content"][0]["text"]
        for frame in frames
        if frame["type"] == "assistant"
    ]
    assert assistant_texts == ["A", "B"]
    assert frames[-1]["type"] == "result" and frames[-1]["result"] == "AB"

    raw_log = log_path.read_text()
    assert "sk-super-secret-anthropic-key-123456" not in raw_log
    assert "plain-secret-value" not in raw_log
    assert "s3cr3t-value" not in raw_log
    events = _log_events(log_path)
    starts = [event for event in events if event["event"] == "start"]
    assert len(starts) == 3
    assert starts[0]["agent"] == "claude"
    assert starts[0]["prompt"] == "hello [REDACTED]"
    assert starts[0]["env"]["ANTHROPIC_API_KEY"] == "[REDACTED]"
    assert starts[0]["env"]["OPENAI_API_KEY"] == "[REDACTED]"
    assert starts[1]["resume_id"] == "sess-42" and starts[1]["model"] == "sonnet"
    assert starts[1]["session_id"] == "sess-42"


def test_claude_stream_input_and_sigterm_interrupt(tmp_path: Path) -> None:
    env, log_path, _ = _env(
        tmp_path,
        {
            "rules": [{"match_prompt_contains": "long", "reply": "late", "sleep_before_finish_s": 10.0}],
            "default": {"reply": "Stream Echo: {prompt}", "session_id_prefix": "fake-sess"},
        },
    )
    proc = subprocess.Popen(
        ["claude", "--input-format", "stream-json", "--output-format", "stream-json"],
        env=env,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    assert proc.stdin is not None and proc.stdout is not None
    init = json.loads(proc.stdout.readline())
    assert init["type"] == "system"
    proc.stdin.write(
        json.dumps({"type": "user", "message": {"role": "user", "content": "hi stream"}}) + "\n"
    )
    proc.stdin.flush()
    lines: list[dict[str, Any]] = []
    deadline = time.monotonic() + 5.0
    while time.monotonic() < deadline:
        line = proc.stdout.readline()
        if not line:
            break
        frame = json.loads(line)
        lines.append(frame)
        if frame.get("type") == "result":
            break
    assert any(frame.get("type") == "assistant" for frame in lines)
    result = next(frame for frame in lines if frame.get("type") == "result")
    assert result["result"] == "Stream Echo: hi stream"
    proc.stdin.close()
    assert proc.wait(timeout=5) == 0

    long_proc = subprocess.Popen(
        ["claude", "-p", "long task", "--output-format", "json"],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    time.sleep(0.4)
    long_proc.terminate()
    assert long_proc.wait(timeout=5) == 143
    events = _log_events(log_path)
    assert any(event.get("event") == "interrupted" and event.get("signal") == "SIGTERM" for event in events)


def test_codex_exec_resume_and_app_server(tmp_path: Path) -> None:
    env, log_path, _ = _env(
        tmp_path,
        {
            "rules": [
                {"match_prompt_contains": "slow", "reply": "slow reply", "sleep_before_finish_s": 5.0},
                {"match_resume_id": "thr-9", "session_id": "thr-9", "reply": "Resumed codex"},
            ],
            "default": {"reply": "Echo: {prompt}", "session_id_prefix": "fake-codex"},
        },
    )
    executed = subprocess.run(
        ["codex", "exec", "hello", "--json"],
        env=env,
        capture_output=True,
        text=True,
        timeout=10,
        check=True,
    )
    frames = [json.loads(line) for line in executed.stdout.splitlines() if line.strip()]
    assert frames[0]["type"] == "thread.started" and frames[0]["thread_id"].startswith("fake-codex-")
    assert any(
        frame["type"] == "item.completed"
        and frame["item"]["type"] == "agent_message"
        and frame["item"]["text"] == "Echo: hello"
        for frame in frames
    )
    assert frames[-1]["type"] == "turn.completed"

    resumed = subprocess.run(
        ["codex", "exec", "resume", "thr-9", "again", "--json"],
        env=env,
        capture_output=True,
        text=True,
        timeout=10,
        check=True,
    )
    resumed_frames = [json.loads(line) for line in resumed.stdout.splitlines() if line.strip()]
    assert resumed_frames[0]["thread_id"] == "thr-9"
    assert any(
        frame.get("item", {}).get("text") == "Resumed codex"
        for frame in resumed_frames
        if frame["type"] == "item.completed"
    )

    plain = subprocess.run(
        ["codex", "resume", "thr-9", "again"],
        env=env,
        capture_output=True,
        text=True,
        timeout=10,
        check=True,
    )
    assert plain.stdout.strip() == "Resumed codex"

    events = _log_events(log_path)
    assert any(event["agent"] == "codex" and event["event"] == "start" for event in events)
    assert any(event.get("resume_id") == "thr-9" and event.get("session_id") == "thr-9" for event in events)

    server = subprocess.Popen(
        ["codex", "app-server"],
        env=env,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    assert server.stdin is not None and server.stdout is not None

    def send(payload: dict[str, Any]) -> None:
        server.stdin.write(json.dumps(payload) + "\n")
        server.stdin.flush()

    def read_until(method_or_pred: Any, timeout: float = 5.0) -> list[dict[str, Any]]:
        collected: list[dict[str, Any]] = []
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            line = server.stdout.readline()
            assert line, "app-server closed stdout unexpectedly"
            message = json.loads(line)
            collected.append(message)
            if callable(method_or_pred):
                if method_or_pred(message):
                    return collected
            elif message.get("method") == method_or_pred:
                return collected
        raise AssertionError(f"timed out waiting for {method_or_pred!r}: {collected!r}")

    send({"id": 1, "method": "initialize", "params": {}})
    init = read_until(lambda msg: msg.get("id") == 1)[-1]
    assert "userAgent" in init["result"]
    send({"id": 2, "method": "thread/start", "params": {}})
    started = read_until(lambda msg: msg.get("id") == 2)[-1]
    thread_id = started["result"]["thread"]["id"]
    send({"id": 3, "method": "thread/resume", "params": {"threadId": "thr-9"}})
    resumed_thread = read_until(lambda msg: msg.get("id") == 3)[-1]
    assert resumed_thread["result"]["thread"]["id"] == "thr-9"
    send(
        {
            "id": 4,
            "method": "turn/start",
            "params": {
                "threadId": "thr-9",
                "input": [{"type": "text", "text": "hello"}],
            },
        }
    )
    collected = read_until("turn/completed")
    assert any(msg.get("method") == "item/agentMessage/delta" for msg in collected)
    completed = collected[-1]
    assert completed["params"]["turn"]["status"] == "completed"

    send(
        {
            "id": 5,
            "method": "turn/start",
            "params": {"threadId": "thr-9", "input": [{"type": "text", "text": "slow job"}]},
        }
    )
    time.sleep(0.2)
    send({"id": 6, "method": "turn/interrupt", "params": {"threadId": "thr-9"}})
    interrupted = read_until("turn/completed")
    assert interrupted[-1]["params"]["turn"]["status"] == "interrupted"
    events = _log_events(log_path)
    assert any(event.get("event") == "interrupted" and event.get("signal") == "interrupt" for event in events)
    server.stdin.close()
    assert server.wait(timeout=5) == 0
