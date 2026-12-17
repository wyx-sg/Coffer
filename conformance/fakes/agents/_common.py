"""Shared helpers for the fake `claude` and `codex` agent executables.

Standard library only. Appends one JSON line per lifecycle event to
``$FAKE_AGENT_LOG`` under ``fcntl.flock`` with automatic secret redaction.
"""

from __future__ import annotations

import fcntl
import json
import os
import re
import signal
import subprocess
import sys
import time
from typing import Any

_SENSITIVE_MARKERS = ("SECRET", "TOKEN", "KEY", "PASS", "AUTH", "COOKIE", "CREDENTIAL")
_PATTERN = re.compile(r"(sk-[A-Za-z0-9_-]{10,}|ghp_[A-Za-z0-9]{10,}|xoxb-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{10,})")
_DEFAULT_RULE = {"reply": "Echo: {prompt}", "session_id_prefix": "fake-sess"}


def _registered_secrets() -> list[str]:
    raw = os.environ.get("FAKE_AGENT_REDACT_VALUES", "")
    if not raw:
        return []
    try:
        parsed = json.loads(raw)
    except json.JSONDecodeError:
        return []
    if not isinstance(parsed, list):
        return []
    return [str(item) for item in parsed if isinstance(item, str) and item]


def redact_text(text: str) -> str:
    result = text
    for secret in _registered_secrets():
        if secret:
            result = result.replace(secret, "[REDACTED]")
    return _PATTERN.sub("[REDACTED]", result)


def redact_env(env: dict[str, str]) -> dict[str, str]:
    redacted: dict[str, str] = {}
    for key, value in env.items():
        upper = key.upper()
        if any(marker in upper for marker in _SENSITIVE_MARKERS):
            redacted[key] = "[REDACTED]"
        else:
            redacted[key] = redact_text(value)
    return redacted


def append_log(event: dict[str, Any]) -> None:
    path = os.environ.get("FAKE_AGENT_LOG")
    if not path:
        return
    record = {"ts": time.time(), "pid": os.getpid(), **event}
    parent = os.path.dirname(path)
    if parent:
        os.makedirs(parent, exist_ok=True)
    with open(path, "a", encoding="utf-8") as handle:
        fcntl.flock(handle.fileno(), fcntl.LOCK_EX)
        try:
            handle.write(json.dumps(record) + "\n")
            handle.flush()
        finally:
            fcntl.flock(handle.fileno(), fcntl.LOCK_UN)


def install_signal_handlers(agent: str) -> None:
    def handle(signum: int, _frame: Any) -> None:
        name = signal.Signals(signum).name
        append_log({"agent": agent, "event": "interrupted", "signal": name})
        code = 130 if signum == signal.SIGINT else 143
        os._exit(code)

    signal.signal(signal.SIGTERM, handle)
    signal.signal(signal.SIGINT, handle)


def load_script() -> dict[str, Any]:
    path = os.environ.get("FAKE_AGENT_SCRIPT")
    if not path or not os.path.exists(path):
        return {}
    try:
        with open(path, encoding="utf-8") as handle:
            parsed = json.load(handle)
    except (OSError, json.JSONDecodeError):
        return {}
    return parsed if isinstance(parsed, dict) else {}


def select_rule(script: dict[str, Any], *, prompt: str, resume_id: str, agent: str) -> dict[str, Any]:
    rules = script.get("rules")
    if not isinstance(rules, list):
        rules = []
    for rule in rules:
        if not isinstance(rule, dict):
            continue
        if "match_prompt_contains" in rule and str(rule["match_prompt_contains"]) not in prompt:
            continue
        if "match_resume_id" in rule and str(rule["match_resume_id"]) != (resume_id or ""):
            continue
        if "match_agent" in rule and str(rule["match_agent"]) != agent:
            continue
        return rule
    default = script.get("default")
    merged = dict(_DEFAULT_RULE)
    if isinstance(default, dict):
        merged.update(default)
    return merged


def _next_session_counter() -> int:
    path = os.environ.get("FAKE_AGENT_LOG")
    if not path:
        return 1
    counter_path = f"{path}.counter"
    try:
        with open(counter_path, "a+", encoding="utf-8") as handle:
            fcntl.flock(handle.fileno(), fcntl.LOCK_EX)
            try:
                handle.seek(0)
                raw = handle.read().strip()
                value = int(raw) + 1 if raw.isdigit() else 1
                handle.seek(0)
                handle.truncate()
                handle.write(str(value))
                handle.flush()
                return value
            finally:
                fcntl.flock(handle.fileno(), fcntl.LOCK_UN)
    except OSError:
        return 1


def resolve_session(rule: dict[str, Any], resume_id: str | None) -> str:
    if rule.get("session_id"):
        return str(rule["session_id"])
    if resume_id:
        return resume_id
    prefix = str(rule.get("session_id_prefix") or "fake-sess")
    return f"{prefix}-{_next_session_counter()}"


def render_template(text: str, prompt: str) -> str:
    return text.replace("{prompt}", prompt)


def rule_chunks(rule: dict[str, Any], prompt: str) -> list[str]:
    chunks = rule.get("chunks")
    if isinstance(chunks, list) and chunks:
        return [render_template(str(chunk), prompt) for chunk in chunks]
    reply = rule.get("reply")
    if reply is None:
        reply = _DEFAULT_RULE["reply"]
    return [render_template(str(reply), prompt)]


def log_start(
    agent: str,
    *,
    argv: list[str],
    prompt: str,
    resume_id: str | None,
    model: str | None,
    session_id: str,
) -> None:
    append_log(
        {
            "agent": agent,
            "event": "start",
            "argv": [redact_text(arg) for arg in argv],
            "cwd": redact_text(os.getcwd()),
            "prompt": redact_text(prompt),
            "resume_id": resume_id,
            "model": model,
            "session_id": session_id,
            "env": redact_env(dict(os.environ)),
        }
    )


def run_rule_commands(rule: dict[str, Any]) -> None:
    commands = rule.get("run_command")
    if not isinstance(commands, list) or not commands:
        return
    argv: list[str] = []
    for item in commands:
        text = str(item)
        if text.startswith("$") and text[1:] in os.environ:
            argv.append(os.environ[text[1:]])
        else:
            argv.append(text)
    capture = rule.get("capture_output")
    try:
        proc = subprocess.run(
            argv,
            env=os.environ.copy(),
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        entry: dict[str, Any] = {
            "argv": argv,
            "exit_code": proc.returncode,
            "stdout": proc.stdout,
            "stderr": proc.stderr,
            "ts": time.time(),
        }
    except Exception as exc:  # noqa: BLE001 - fake diagnostics
        entry = {
            "argv": argv,
            "exit_code": -1,
            "stdout": "",
            "stderr": str(exc),
            "ts": time.time(),
        }
    if capture:
        path = str(capture)
        parent = os.path.dirname(path)
        if parent:
            os.makedirs(parent, exist_ok=True)
        with open(path, "a", encoding="utf-8") as handle:
            handle.write(json.dumps(entry) + "\n")


def finish_or_crash(rule: dict[str, Any], *, agent: str, session_id: str) -> None:
    raw_code = rule.get("exit_code")
    code = int(raw_code) if isinstance(raw_code, (int, float, str)) and str(raw_code).isdigit() else 0
    if code != 0:
        stderr = str(rule.get("stderr") or "")
        if stderr:
            sys.stderr.write(stderr)
            if not stderr.endswith("\n"):
                sys.stderr.write("\n")
            sys.stderr.flush()
        append_log({"agent": agent, "event": "finish", "session_id": session_id, "exit_code": code})
        sys.exit(code)


def sleep_before_finish(rule: dict[str, Any]) -> None:
    seconds = rule.get("sleep_before_finish_s")
    if isinstance(seconds, (int, float)) and seconds > 0:
        time.sleep(float(seconds))
