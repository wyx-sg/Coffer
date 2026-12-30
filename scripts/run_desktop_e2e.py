#!/usr/bin/env python3
"""Start an isolated e2e daemon + Vite server and run Playwright checks."""

from __future__ import annotations

import json
import os
import shutil
import signal
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AXREL_BIN = ROOT / "target" / "debug" / "axrel"
UI_DIR = ROOT / "crates" / "axrel-desktop" / "ui"
E2E_DIR = UI_DIR / "e2e"


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def create_fixture(home: Path) -> None:
    axrel_home = home / ".axrel-v2"
    vault = axrel_home / "vault"
    for rel in (
        "skills/demo-skill",
        "knowledge/team",
        "instructions",
        "http-tools",
    ):
        (vault / rel).mkdir(parents=True, exist_ok=True)
    (axrel_home / "local").mkdir(parents=True, exist_ok=True)
    for rel in (".claude", ".codex"):
        (home / rel).mkdir(parents=True, exist_ok=True)
    (vault / "skills" / "demo-skill" / "SKILL.md").write_text(
        "---\nname: demo-skill\ndescription: Demo skill for review\n---\n\n# demo-skill\n"
    )
    (vault / "knowledge" / "team" / "README.md").write_text("# Team\n")
    (vault / "knowledge" / "team" / "doc.md").write_text(
        "---\ntitle: Team Guide\n---\n\n# Team Guide\n\nUseful runbook content.\n"
    )
    (vault / "instructions" / "global.md").write_text("global instruction\n")
    (vault / "http-tools" / "demo-tools.toml").write_text(
        '[group]\nname = "demo-tools"\ndefault_env = "test"\n\n'
        '[env.test]\nbase_url = "http://127.0.0.1:9"\n\n'
        '[env.live]\nbase_url = "http://127.0.0.1:9"\n\n'
        '[[tool]]\nname = "ping"\nmethod = "GET"\npath = "/ping"\n'
        'description = "Ping demo tool"\nrisk = "read"\n'
        'input_schema = { type = "object" }\n\n'
        '[[tool]]\nname = "delete_item"\nmethod = "DELETE"\npath = "/items/1"\n'
        'description = "Delete demo item"\nrisk = "destructive"\n'
        'input_schema = { type = "object" }\n'
    )
    (vault / "mcp.toml").write_text(
        '[[server]]\nname = "demo-mcp"\ntransport = "http"\n'
        'url = "http://127.0.0.1:9/mcp"\nenabled = true\n'
    )
    (axrel_home / "local" / "channels.toml").write_text(
        '[[channel]]\nuid = "e2e-seatalk"\nname = "e2e-seatalk"\n'
        'channel_type = "seatalk"\nenabled = false\ndefault_agent = "claude"\n'
        'app_id = "e2e-app"\napp_secret_ref = "secret://e2e_key"\n'
    )
    (axrel_home / "local" / "channel-peers.json").write_text(
        json.dumps(
            {
                "peers": {
                    "e2e-seatalk": [
                        {
                            "chat_id": "user-1",
                            "sender_id": "user-1",
                            "display_name": "Alice",
                            "paired_at": 1700000000,
                        }
                    ]
                }
            }
        )
    )


def http_json(url: str, timeout: float = 2.0):
    req = urllib.request.Request(url, headers={"Host": url.split("/")[2]})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return resp.status, json.loads(resp.read().decode())


def wait_http(url: str, deadline: float, *, expect_status: int = 200) -> bool:
    while time.monotonic() < deadline:
        try:
            req = urllib.request.Request(url, headers={"Host": url.split("/")[2]})
            with urllib.request.urlopen(req, timeout=1.0) as resp:
                if resp.status == expect_status:
                    return True
        except (urllib.error.URLError, TimeoutError, OSError, ValueError):
            pass
        time.sleep(0.15)
    return False


def cli(env: dict[str, str], *args: str, stdin: str | None = None, timeout: float = 20.0):
    proc = subprocess.run(
        [str(AXREL_BIN), *args],
        cwd=env["HOME"],
        env=env,
        input=stdin,
        capture_output=True,
        text=True,
        timeout=timeout,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"axrel {' '.join(args)} failed ({proc.returncode}): "
            f"{proc.stderr.strip() or proc.stdout.strip()}"
        )
    return proc


def http_post(url: str, payload: dict) -> None:
    import urllib.request

    body = json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(
        url,
        data=body,
        method="POST",
        headers={
            "Host": url.split("/")[2],
            "content-type": "application/json",
        },
    )
    with urllib.request.urlopen(req, timeout=5) as resp:
        if resp.status >= 300:
            raise RuntimeError(f"POST {url} failed: HTTP {resp.status}")


def seed_runtime_data(tcp_base: str, axrel_home: Path) -> None:
    http_post(
        f"{tcp_base}/v1/secrets",
        {"name": "e2e_key", "value": "sk-e2e-dummy-key"},
    )
    http_post(
        f"{tcp_base}/v1/providers",
        {
            "name": "E2E",
            "kind": "anthropic",
            "base_url": "http://127.0.0.1:9",
            "secret": "secret://e2e_key",
            "enabled": True,
            "secret_value": "sk-e2e-dummy-key",
            "models": ["e2e-model"],
        },
    )
    http_post(
        f"{tcp_base}/v1/approvals",
        {
            "kind": "external_r3",
            "tool": "demo-tools:delete_item",
            "env": "live",
            "summary": "DELETE https://api.example.com/items/42",
            "target_digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "ttl_secs": 300,
        },
    )
    db_path = axrel_home / "runs.db"
    deadline = time.monotonic() + 5.0
    last_error: Exception | None = None
    while time.monotonic() < deadline:
        try:
            conn = sqlite3.connect(db_path, timeout=5)
            conn.execute(
                "INSERT OR REPLACE INTO remote_sessions "
                "(id, source, agent, native_session_id, cwd, title, updated_at) "
                "VALUES ('sess-e2e', 'seatalk', 'claude', 'native-e2e', "
                "'/tmp/workspace', 'E2E Review Thread', unixepoch())"
            )
            conn.commit()
            conn.close()
            return
        except sqlite3.Error as exc:
            last_error = exc
            time.sleep(0.2)
    raise RuntimeError(f"failed to seed remote_sessions: {last_error}")


def stop(proc: subprocess.Popen[bytes] | None) -> None:
    if proc is None or proc.poll() is not None:
        return
    try:
        os.killpg(os.getpgid(proc.pid), signal.SIGTERM)
        proc.wait(timeout=5)
    except Exception:
        try:
            os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
        except Exception:
            pass


def main() -> int:
    if not AXREL_BIN.is_file():
        print(f"missing {AXREL_BIN}; run `cargo build -p axrel-cli --features e2e`", file=sys.stderr)
        return 1
    if not (E2E_DIR / "node_modules" / "playwright").is_dir():
        print("missing e2e node_modules; run npm install in crates/axrel-desktop/ui/e2e", file=sys.stderr)
        return 1
    home = Path(tempfile.mkdtemp(prefix="axrel-desktop-e2e-"))
    create_fixture(home)
    axrel_home = home / ".axrel-v2"
    daemon_log = (axrel_home / "e2e-daemon.log").open("wb")
    vite_log = (home / "vite.log").open("wb")
    daemon_proc: subprocess.Popen[bytes] | None = None
    vite_proc: subprocess.Popen[bytes] | None = None
    ok = False
    try:
        tcp_port = free_port()
        proxy_port = free_port()
        env = {
            "HOME": str(home),
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
            "LANG": "en_US.UTF-8",
            "LC_ALL": "en_US.UTF-8",
            "AXREL_TEST_KEY_HEX": "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff",
            "AXREL_PROXY_PORT": str(proxy_port),
            "NO_PROXY": "127.0.0.1,localhost",
            "no_proxy": "127.0.0.1,localhost",
        }
        daemon_proc = subprocess.Popen(
            [str(AXREL_BIN), "daemon", "--e2e-tcp-port", str(tcp_port)],
            cwd=str(home),
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=daemon_log,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        if not wait_http(f"http://127.0.0.1:{tcp_port}/v1/status", time.monotonic() + 12.0):
            raise RuntimeError("e2e daemon did not become ready")
        seed_runtime_data(f"http://127.0.0.1:{tcp_port}", axrel_home)
        bare = home / "remote.git"
        subprocess.run(
            ["git", "init", "--bare", str(bare)],
            cwd=str(home),
            env=env,
            capture_output=True,
            check=True,
        )
        import urllib.error

        sync_url = f"http://127.0.0.1:{tcp_port}/v1/sync/remote"
        sync_req = urllib.request.Request(
            sync_url,
            data=json.dumps({"url": str(bare)}).encode("utf-8"),
            method="PUT",
            headers={"Host": f"127.0.0.1:{tcp_port}", "content-type": "application/json"},
        )
        try:
            with urllib.request.urlopen(sync_req, timeout=30) as resp:
                sync_body = resp.read().decode()
        except urllib.error.HTTPError as exc:
            raise RuntimeError(f"could not configure e2e sync remote: HTTP {exc.code} {exc.read().decode()}") from exc
        if not json.loads(sync_body).get("ok"):
            raise RuntimeError(f"e2e sync setup did not succeed: {sync_body}")

        vite_port = free_port()
        vite_env = dict(os.environ)
        vite_env["AXREL_E2E_TCP_URL"] = f"http://127.0.0.1:{tcp_port}"
        vite_proc = subprocess.Popen(
            [
                "npm",
                "--prefix",
                str(UI_DIR),
                "run",
                "dev",
                "--",
                "--host",
                "127.0.0.1",
                "--port",
                str(vite_port),
                "--strictPort",
            ],
            cwd=str(ROOT),
            env=vite_env,
            stdin=subprocess.DEVNULL,
            stdout=vite_log,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        if not wait_http(f"http://127.0.0.1:{vite_port}/", time.monotonic() + 20.0):
            raise RuntimeError("Vite dev server did not become ready")
        test_env = dict(os.environ)
        test_env["AXREL_E2E_URL"] = f"http://127.0.0.1:{vite_port}"
        result = subprocess.run(
            ["node", str(E2E_DIR / "run_e2e.mjs")],
            cwd=str(E2E_DIR),
            env=test_env,
            capture_output=True,
            text=True,
            check=False,
        )
        sys.stdout.write(result.stdout)
        sys.stderr.write(result.stderr)
        if result.returncode != 0:
            raise RuntimeError(f"Playwright e2e failed with exit code {result.returncode}")
        ok = True
        return 0
    except Exception as exc:
        print(f"E2E FAILED: {exc}", file=sys.stderr)
        return 1
    finally:
        stop(vite_proc)
        stop(daemon_proc)
        daemon_log.close()
        vite_log.close()
        if not ok:
            for label, path in (
                ("daemon stdout", axrel_home / "e2e-daemon.log"),
                ("daemon log", axrel_home / "logs" / "daemon.log"),
                ("vite", home / "vite.log"),
            ):
                if path.exists():
                    text = path.read_text(errors="replace")[-3000:]
                    print(f"--- {label} ---\n{text}", file=sys.stderr)
        if os.environ.get("AXREL_KEEP_E2E_TMP") == "1" or not ok:
            print(f"e2e fixture kept at {home}", file=sys.stderr)
        else:
            shutil.rmtree(home, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
