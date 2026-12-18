"""C4: trace correlation, log CLI, task usage, experiments, SQLite migrations,
LaunchAgent lifecycle, uninstall and system notifications."""

from __future__ import annotations

import hashlib
import json
import os
import plistlib
import shutil
import socket
import sqlite3
import stat
import sys
import time
from pathlib import Path

import httpx
import pytest

from capabilities import requires
from fakes.model_provider import FakeModelProvider

REPO_ROOT = Path(__file__).resolve().parents[2]


def _uds(driver) -> httpx.Client:
    sock = driver.vault().parent / "run" / "daemon.sock"
    transport = httpx.HTTPTransport(uds=str(sock))
    return httpx.Client(transport=transport, base_url="http://localhost", timeout=10.0)


def _daemon_home(driver) -> Path:
    return driver.vault().parent


def _wait_for(predicate, timeout: float = 5.0, interval: float = 0.05):
    deadline = time.monotonic() + timeout
    last = None
    while time.monotonic() < deadline:
        last = predicate()
        if last:
            return last
        time.sleep(interval)
    return last


@requires("ops.trace_correlation")
def test_trace_header_roundtrip_and_sanitization(driver) -> None:
    with _uds(driver) as http:
        ok = http.get("/v1/status", headers={"X-Coffer-Trace": "trace-abc_123"})
        assert ok.status_code == 200
        assert ok.headers.get("x-coffer-trace") == "trace-abc_123"

        bad_header = ("bad!value_" * 20) + "x" * 80
        sanitized = http.get("/v1/status", headers={"X-Coffer-Trace": bad_header})
        assert sanitized.status_code == 200
        echoed = sanitized.headers.get("x-coffer-trace", "")
        assert 0 < len(echoed) <= 64
        assert all(c.isalnum() or c in "._:-" for c in echoed)

        created = http.post(
            "/v1/secrets",
            headers={"X-Coffer-Trace": "trace-audit-1"},
            json={"name": "trace_secret", "value": "trace-secret-value"},
        )
        assert created.status_code == 200, created.text

    audit = driver.cli("log", "--trace", "trace-audit-1", "--json")
    assert audit.exit_code == 0, audit.stderr
    entries = audit.json()["entries"]
    assert entries and all(e["trace_id"] == "trace-audit-1" for e in entries)
    assert any(e["action"] == "secret.set" for e in entries)

    daemon_log = driver.cli("log", "--daemon", "--trace", "trace-audit-1", "--json")
    assert daemon_log.exit_code == 0, daemon_log.stderr
    lines = daemon_log.json()["lines"]
    assert lines and all(line["trace_id"] == "trace-audit-1" for line in lines)
    assert any("POST /v1/secrets" in line["msg"] for line in lines)
    # Sanitized long header must appear as one log line, never multiple injected lines.
    log_path = _daemon_home(driver) / "logs" / "daemon.log"
    for raw in log_path.read_text().splitlines():
        parsed = json.loads(raw)
        assert len(parsed.get("trace_id", "")) <= 64

    # CLI --json errors carry the process trace_id.
    failed = driver.cli("config", "experiment", "enable", "definitely_unknown", "--json")
    assert failed.exit_code != 0
    envelope = json.loads(failed.stderr.strip().splitlines()[-1])
    assert envelope["error_code"] == "unknown_experiment"
    assert len(envelope["trace_id"]) == 16


@requires("ops.log_cli")
def test_log_cli_audit_daemon_mcp_filters(driver, isolated_home: Path) -> None:
    secret_token = "mcp-secret-token-for-log-masking"
    assert driver.cli("secret", "set", "mcp_token", "--stdin", "--json", stdin=secret_token).exit_code == 0

    config_path = isolated_home / "mcp_log_tools.json"
    log_path = isolated_home / "mcp_log_calls.jsonl"
    config_path.write_text(
        json.dumps(
            {
                "tools": [
                    {
                        "name": "get_ok",
                        "description": "Read something",
                        "annotations": {"readOnlyHint": True},
                        "inputSchema": {"type": "object", "properties": {}},
                        "behavior": {"kind": "ok", "result": {"ok": True}},
                    }
                ]
            }
        )
    )
    wrapper = isolated_home / "mcp_wrapper.py"
    wrapper.write_text(
        "import os, sys\n"
        "sys.stderr.write('UPSTREAM_NOISE token=' + os.environ.get('MCP_TOKEN', '') + '\\n')\n"
        "sys.stderr.flush()\n"
        "os.execv(sys.executable, [sys.executable, '-m', 'conformance.fakes.mcp_server', "
        "'--transport', 'stdio', '--config', sys.argv[1], '--log', sys.argv[2]])\n"
    )
    mcp_toml = driver.vault() / "mcp.toml"
    mcp_toml.write_text(
        '[[server]]\nname = "local"\ntransport = "stdio"\n'
        f"command = {json.dumps(sys.executable)}\n"
        f"args = [{json.dumps(str(wrapper))}, {json.dumps(str(config_path))}, {json.dumps(str(log_path))}]\n"
        '[server.env]\n'
        f"PYTHONPATH = {json.dumps(str(REPO_ROOT))}\n"
        'MCP_TOKEN = "secret://mcp_token"\n'
    )
    from tests.helpers import approve_pending_bindings

    warm = driver.cli("tools", "list", "--json")
    assert warm.exit_code == 0, warm.stderr
    assert approve_pending_bindings(driver, secret="mcp_token")
    with _uds(driver) as http:
        refreshed = http.post("/v1/mcp/local/refresh")
        assert refreshed.status_code == 200, refreshed.text
        called = http.post(
            "/v1/tools/call",
            headers={"X-Coffer-Trace": "mcp-trace-1"},
            json={"name": "local:get_ok", "args": {}},
        )
        assert called.status_code == 200, called.text
        created = http.post(
            "/v1/secrets",
            headers={"X-Coffer-Trace": "audit-trace-log"},
            json={"name": "log_secret", "value": "log-secret-value"},
        )
        assert created.status_code == 200, created.text

    upstream_log = _daemon_home(driver) / "logs" / "upstream" / "local.log"
    assert _wait_for(lambda: upstream_log.exists() and upstream_log.stat().st_size > 0), (
        f"upstream stderr log was not written: {upstream_log}"
    )
    upstream_text = upstream_log.read_text()
    assert "UPSTREAM_NOISE" in upstream_text
    assert secret_token not in upstream_text
    assert "***" in upstream_text
    daemon_text = (_daemon_home(driver) / "logs" / "daemon.log").read_text()
    assert "UPSTREAM_NOISE" not in daemon_text
    assert secret_token not in daemon_text

    # Default audit log query + trace/limit/since filters.
    audit = driver.cli("log", "--json")
    assert audit.exit_code == 0, audit.stderr
    assert audit.json()["entries"]
    filtered = driver.cli("log", "--trace", "audit-trace-log", "--limit", "1", "--json")
    assert filtered.exit_code == 0, filtered.stderr
    entries = filtered.json()["entries"]
    assert len(entries) == 1 and entries[0]["trace_id"] == "audit-trace-log"
    future = driver.cli("log", "--since", "2035-01-01T00:00:00Z", "--json")
    assert future.exit_code == 0 and future.json()["entries"] == []
    recent = driver.cli("log", "--since", "15m", "--limit", "500", "--json")
    assert recent.exit_code == 0 and len(recent.json()["entries"]) >= 2

    # Daemon structured log HTTP lines.
    daemon_lines = driver.cli("log", "--daemon", "--json")
    assert daemon_lines.exit_code == 0, daemon_lines.stderr
    assert daemon_lines.json()["lines"]
    only_trace = driver.cli("log", "--daemon", "--trace", "mcp-trace-1", "--json").json()["lines"]
    assert only_trace and all(l["trace_id"] == "mcp-trace-1" for l in only_trace)
    level_filter = driver.cli("log", "--daemon", "--level", "ERROR", "--json")
    assert level_filter.exit_code == 0
    assert all(l["level"].upper() == "ERROR" for l in level_filter.json()["lines"])

    # MCP invocation rows with trace/server filters.
    mcp_rows = driver.cli("log", "--mcp", "--json")
    assert mcp_rows.exit_code == 0, mcp_rows.stderr
    mcp_entries = mcp_rows.json()["entries"]
    assert mcp_entries
    assert any(
        e["trace_id"] == "mcp-trace-1"
        and e["server"] == "local"
        and e["tool"] == "get_ok"
        and e["outcome"] == "ok"
        for e in mcp_entries
    )
    traced = driver.cli("log", "--mcp", "--trace", "mcp-trace-1", "--json").json()["entries"]
    assert traced and all(e["trace_id"] == "mcp-trace-1" for e in traced)
    other_server = driver.cli("log", "--mcp", "--server", "nosuch", "--json").json()["entries"]
    assert other_server == []

    # Upstream stderr tail is read directly from the isolated file.
    stderr_read = driver.cli("log", "--mcp", "--stderr", "--server", "local", "--json")
    assert stderr_read.exit_code == 0, stderr_read.stderr
    payload = stderr_read.json()
    assert any("UPSTREAM_NOISE" in line for line in payload["lines"])
    assert secret_token not in stderr_read.stdout

    conflict = driver.cli("log", "--daemon", "--mcp", "--json")
    assert conflict.exit_code != 0


@requires("ops.usage_by_task")
def test_proxy_usage_by_task_and_header_stripping(driver) -> None:
    upstream_key = "sk-task-usage-upstream"
    with FakeModelProvider(anthropic_key=upstream_key) as upstream:
        deadline = time.monotonic() + 8.0
        bound_addr = ""
        while time.monotonic() < deadline:
            status = driver.cli("status", "--json")
            if status.exit_code == 0:
                proxy = status.json().get("proxy") or {}
                if proxy.get("status") == "running" and proxy.get("bound_addr"):
                    bound_addr = proxy["bound_addr"]
                    break
            time.sleep(0.1)
        assert bound_addr, "managed proxy did not become ready"
        added = driver.cli(
            "provider", "add",
            "--name", "corp", "--kind", "anthropic",
            "--base-url", upstream.base_url,
            "--secret", "corp_key", "--secret-value", upstream_key,
            "--model", "deepseek-v3", "--json",
        )
        assert added.exit_code == 0, added.stderr
        from tests.helpers import approve_pending_bindings

        assert approve_pending_bindings(driver, secret="corp_key")
        token = driver.cli("proxy", "token", "--agent", "claude").stdout.strip()
        assert token
        upstream.enqueue_response(input_tokens=11, output_tokens=7, cache_read_tokens=3, cache_write_tokens=2)
        upstream.enqueue_response(input_tokens=5, output_tokens=4, cache_read_tokens=1, cache_write_tokens=0)
        client = httpx.Client(trust_env=False, timeout=10.0)
        first = client.post(
            f"http://{bound_addr}/corp/v1/messages",
            headers={"x-api-key": token, "X-Coffer-Task-Id": "task-42", "X-Coffer-Trace": "proxy-trace-42"},
            json={"model": "deepseek-v3", "stream": True, "messages": []},
        )
        assert first.status_code == 200, first.text
        assert first.headers.get("x-coffer-trace") == "proxy-trace-42"
        second = client.post(
            f"http://{bound_addr}/t/task-99/corp/v1/messages",
            headers={"x-api-key": token},
            json={"model": "deepseek-v3", "stream": True, "messages": []},
        )
        assert second.status_code == 200, second.text
        assert second.headers.get("x-coffer-trace")

        posted = _wait_for(
            lambda: [
                r for r in upstream.requests if r.method == "POST" and r.path == "/v1/messages"
            ] if len([r for r in upstream.requests if r.method == "POST"]) >= 2 else None
        )
        assert posted and len(posted) >= 2
        for req in posted[-2:]:
            assert req.path == "/v1/messages"
            assert "/t/task-99" not in req.path
            assert "x-coffer-task-id" not in req.headers
            assert "x-coffer-trace" not in req.headers

        usage = None

        def poll_usage():
            nonlocal usage
            res = driver.cli("usage", "--by-task", "--json")
            if res.exit_code == 0:
                tasks = {t["task_id"]: t for t in res.json().get("tasks", [])}
                if "task-42" in tasks and "task-99" in tasks:
                    usage = tasks
                    return True
            return False

        assert _wait_for(poll_usage, timeout=6.0), driver.cli("usage", "--by-task", "--json").stdout
        assert usage is not None
        t42 = usage["task-42"]
        assert t42["requests"] == 1
        assert t42["input_tokens"] == 11 and t42["output_tokens"] == 7
        assert t42["cache_read_tokens"] == 3 and t42["cache_write_tokens"] == 2
        assert t42["cache_hit_ratio_pct"] == pytest.approx(3 / 14 * 100, rel=1e-3)
        t99 = usage["task-99"]
        assert t99["input_tokens"] == 5 and t99["output_tokens"] == 4
        one = driver.cli("usage", "--by-task", "--task", "task-42", "--json")
        assert one.exit_code == 0
        assert [t["task_id"] for t in one.json()["tasks"]] == ["task-42"]
        future = driver.cli("usage", "--by-task", "--since", "2035-01-01T00:00:00Z", "--json")
        assert future.exit_code == 0 and future.json()["tasks"] == []


@requires("ops.experiments")
def test_experiments_registry_fail_closed(driver) -> None:
    listed = driver.cli("config", "experiment", "list", "--json")
    assert listed.exit_code == 0, listed.stderr
    assert listed.json()["experiments"] == []

    enabled = driver.cli("config", "experiment", "enable", "proxy_task_path_routing", "--json")
    assert enabled.exit_code != 0
    error = json.loads(enabled.stderr.strip().splitlines()[-1])
    assert error["error_code"] == "unknown_experiment"
    assert not (_daemon_home(driver) / "local" / "experiments.toml").exists()
    assert not (driver.vault() / "experiments.toml").exists()

    unknown = driver.cli("config", "experiment", "enable", "auto_backup_runs_db", "--json")
    assert unknown.exit_code != 0
    error = json.loads(unknown.stderr.strip().splitlines()[-1])
    assert error["error_code"] == "unknown_experiment"

    with _uds(driver) as http:
        api_list = http.get("/v1/config/experiments")
        assert api_list.status_code == 200
        assert api_list.json()["experiments"] == []
        bad = http.post(
            "/v1/config/experiments/proxy_task_path_routing", json={"enabled": True}
        )
        assert bad.status_code == 400 and bad.json()["error_code"] == "unknown_experiment"


@requires("core.status")
def test_preferences_server_persistence_and_validation(driver) -> None:
    with _uds(driver) as http:
        initial = http.get("/v1/preferences")
        assert initial.status_code == 200, initial.text
        assert initial.json() == {"editor": "system", "terminal": "Terminal"}
        updated = http.put("/v1/preferences", json={"editor": "Zed", "terminal": "iTerm2"})
        assert updated.status_code == 200, updated.text
        assert updated.json() == {"editor": "Zed", "terminal": "iTerm2"}
        fetched = http.get("/v1/preferences")
        assert fetched.json() == {"editor": "Zed", "terminal": "iTerm2"}
        partial = http.put("/v1/preferences", json={"terminal": "Ghostty"})
        assert partial.status_code == 200
        assert partial.json() == {"editor": "Zed", "terminal": "Ghostty"}
        bad = http.put("/v1/preferences", json={"editor": "bad\nvalue"})
        assert bad.status_code == 400
        assert bad.json()["error_code"] == "invalid_preferences"
    prefs_path = _daemon_home(driver) / "local" / "preferences.toml"
    assert prefs_path.exists()
    assert stat.S_IMODE(os.stat(prefs_path).st_mode) == 0o600
    assert 'editor = "Zed"' in prefs_path.read_text()
    assert not (driver.vault() / "preferences.toml").exists()


@requires("core.status")
def test_daemon_single_instance_lock_and_v1_layout_guard(
    driver, home_factory, driver_factory
) -> None:
    import subprocess

    if getattr(driver, "name", None) != "v2":
        pytest.skip("v2 daemon lock and v1 layout guard fixture")
    sock = driver.vault().parent / "run" / "daemon.sock"
    assert sock.exists()
    second = subprocess.run(
        [str(driver._v2_bin), "daemon"],
        cwd=str(driver._home),
        env=driver._env,
        capture_output=True,
        text=True,
        timeout=15,
        stdin=subprocess.DEVNULL,
        check=False,
    )
    assert second.returncode != 0
    assert "daemon_already_running" in second.stderr + second.stdout
    assert sock.exists()
    assert driver.cli("status", "--json").exit_code == 0

    v1_home = home_factory()
    v1_dir = v1_home / ".coffer-v2"
    (v1_dir / "vault").mkdir(parents=True, exist_ok=True)
    (v1_dir / "vault" / "manifest.json").write_text('{"schema_version": 3}')
    with pytest.raises(RuntimeError) as exc:
        with driver_factory.start(v1_home):
            pass
    assert "v1_layout_detected" in str(exc.value)
    assert not (v1_dir / "runs.db").exists()


@requires("ops.sqlite_migrations")
def test_sqlite_migration_pre_backup_and_too_new_guard(driver_factory, home_factory) -> None:
    home = home_factory()
    coffer_home = home / ".coffer-v2"
    coffer_home.mkdir(parents=True, exist_ok=True)
    db_path = coffer_home / "runs.db"
    conn = sqlite3.connect(db_path)
    conn.executescript(
        """
        CREATE TABLE audit_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ts INTEGER NOT NULL DEFAULT (unixepoch()),
            actor TEXT NOT NULL,
            action TEXT NOT NULL,
            target TEXT NOT NULL,
            outcome TEXT NOT NULL,
            detail TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE proxy_usage (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ts INTEGER NOT NULL DEFAULT (unixepoch()),
            provider TEXT NOT NULL, model TEXT NOT NULL,
            input_tokens INTEGER NOT NULL DEFAULT 0, output_tokens INTEGER NOT NULL DEFAULT 0,
            cache_read_tokens INTEGER NOT NULL DEFAULT 0, cache_write_tokens INTEGER NOT NULL DEFAULT 0,
            ttft_ms INTEGER, latency_ms INTEGER NOT NULL DEFAULT 0, status_code INTEGER NOT NULL DEFAULT 200
        );
        CREATE TABLE remote_sessions (
            id TEXT PRIMARY KEY, source TEXT NOT NULL, agent TEXT NOT NULL,
            native_session_id TEXT NOT NULL, cwd TEXT NOT NULL, title TEXT NOT NULL,
            updated_at INTEGER NOT NULL DEFAULT (unixepoch())
        );
        INSERT INTO audit_log(actor, action, target, outcome, detail)
            VALUES ('legacy', 'legacy.action', 'target', 'ok', 'v1 row');
        PRAGMA user_version = 1;
        """
    )
    conn.commit()
    conn.close()

    with driver_factory.start(home) as drv:
        assert (coffer_home / "runs.db.pre-v1").exists()
        check = sqlite3.connect(db_path)
        version = check.execute("PRAGMA user_version").fetchone()[0]
        rows = check.execute("SELECT actor, action FROM audit_log").fetchall()
        check.close()
        assert version == 5
        assert ("legacy", "legacy.action") in rows
        status = drv.cli("db", "status", "--json")
        assert status.exit_code == 0, status.stderr
        status_json = status.json()
        assert status_json["schema_version"] == 5
        assert status_json["supported_version"] == 5
        backups = []
        for _ in range(8):
            made = drv.cli("db", "backup", "--json")
            assert made.exit_code == 0, made.stderr
            path = Path(made.json()["path"])
            assert path.exists() and path.parent == coffer_home / "backups"
            backups.append(path)
        files = sorted((coffer_home / "backups").glob("runs-*.db"))
        assert len(files) == 7
        with sqlite3.connect(files[-1]) as bconn:
            assert bconn.execute("PRAGMA user_version").fetchone()[0] == 5
            assert bconn.execute(
                "SELECT COUNT(*) FROM audit_log WHERE actor='legacy'"
            ).fetchone()[0] == 1
        status_after = drv.cli("db", "status", "--json").json()
        assert len(status_after["backups"]) == 7

    too_new_home = home_factory()
    too_new_dir = too_new_home / ".coffer-v2"
    too_new_dir.mkdir(parents=True, exist_ok=True)
    too_new_db = too_new_dir / "runs.db"
    conn = sqlite3.connect(too_new_db)
    conn.executescript(
        """
        CREATE TABLE audit_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL DEFAULT (unixepoch()),
            actor TEXT NOT NULL, action TEXT NOT NULL, target TEXT NOT NULL,
            outcome TEXT NOT NULL, detail TEXT NOT NULL DEFAULT ''
        );
        INSERT INTO audit_log(actor, action, target, outcome, detail)
            VALUES ('future', 'future.action', 't', 'ok', '');
        PRAGMA user_version = 999;
        """
    )
    conn.commit()
    conn.close()
    with pytest.raises(RuntimeError) as exc:
        with driver_factory.start(too_new_home):
            pass
    assert "database_schema_too_new" in str(exc.value)
    assert not (too_new_dir / "runs.db.pre-v999").exists()
    verify = sqlite3.connect(too_new_db)
    assert verify.execute("PRAGMA user_version").fetchone()[0] == 999
    assert verify.execute("SELECT COUNT(*) FROM audit_log").fetchone()[0] == 1
    verify.close()


@requires("ops.sqlite_migrations")
def test_sqlite_v4_to_v5_snapshot_and_sync_tables(driver_factory, home_factory) -> None:
    home = home_factory()
    coffer_home = home / ".coffer-v2"
    coffer_home.mkdir(parents=True, exist_ok=True)
    with driver_factory.start(home) as drv:
        assert drv.cli("db", "status", "--json").exit_code == 0
    db_path = coffer_home / "runs.db"
    conn = sqlite3.connect(db_path)
    conn.executescript(
        """
        DROP TABLE IF EXISTS sync_round_files;
        DROP TABLE IF EXISTS sync_rounds;
        DELETE FROM schema_migrations WHERE version = 5;
        PRAGMA user_version = 4;
        """
    )
    conn.commit()
    conn.close()
    with driver_factory.start(home):
        assert (coffer_home / "runs.db.pre-v4").exists()
        check = sqlite3.connect(db_path)
        assert check.execute("PRAGMA user_version").fetchone()[0] == 5
        tables = {
            row[0]
            for row in check.execute(
                "SELECT name FROM sqlite_master WHERE type='table' AND name IN ('sync_rounds','sync_round_files')"
            ).fetchall()
        }
        assert tables == {"sync_rounds", "sync_round_files"}
        assert (
            check.execute(
                "SELECT COUNT(*) FROM schema_migrations WHERE version = 5"
            ).fetchone()[0]
            == 1
        )
        check.close()


@requires("ops.launch_agent")
def test_launch_agent_plist_generation_and_isolation(driver, isolated_home: Path) -> None:
    launch_dir = isolated_home / "Library" / "LaunchAgents"
    launch_dir.mkdir(parents=True, exist_ok=True)
    unrelated = launch_dir / "com.example.unrelated.plist"
    unrelated.write_text("<plist><dict><key>Label</key><string>com.example.unrelated</string></dict></plist>")
    other_coffer = launch_dir / "dev.coffer.other-tool.plist"
    other_coffer.write_text("<plist><dict><key>Label</key><string>dev.coffer.other-tool</string></dict></plist>")
    unrelated_before = unrelated.read_bytes()
    other_before = other_coffer.read_bytes()

    installed = driver.cli("service", "install", "--json")
    assert installed.exit_code == 0, installed.stderr
    status = installed.json()
    assert status["installed"] is True
    plist_path = Path(status["plist_path"])
    assert plist_path.parent == launch_dir
    assert plist_path.name == "dev.coffer.v2.daemon.plist"
    assert status["label"] == "dev.coffer.v2.daemon"
    parsed = plistlib.loads(plist_path.read_bytes())
    assert parsed["Label"] == "dev.coffer.v2.daemon"
    assert parsed["RunAtLoad"] is True
    assert parsed["KeepAlive"] == {"SuccessfulExit": False}
    assert parsed["LimitLoadToSessionType"] == "Aqua"
    assert parsed["EnvironmentVariables"]["PATH"]
    assert status["log_path"].endswith("/logs/daemon.log")
    assert parsed["StandardOutPath"].endswith("/logs/launchd.log")
    assert parsed["StandardErrorPath"] == parsed["StandardOutPath"]
    assert parsed["StandardOutPath"] != status["log_path"]
    args = parsed["ProgramArguments"]
    assert any("coffer" in arg for arg in args)
    assert args[-1] in {"daemon", "--daemon"}

    queried = driver.cli("service", "status", "--json")
    assert queried.exit_code == 0 and queried.json()["label"] == "dev.coffer.v2.daemon"
    assert queried.json()["installed"] is True

    removed = driver.cli("service", "uninstall", "--json")
    assert removed.exit_code == 0, removed.stderr
    assert not plist_path.exists()
    assert unrelated.read_bytes() == unrelated_before
    assert other_coffer.read_bytes() == other_before
    after = driver.cli("service", "status", "--json")
    assert after.exit_code == 0 and after.json()["installed"] is False


def _tree_snapshot(root: Path) -> dict[str, tuple[str, bytes | str, int]]:
    snapshot: dict[str, tuple[str, bytes | str, int]] = {}
    for path in sorted(root.rglob("*")):
        rel = str(path.relative_to(root))
        if path.is_symlink():
            snapshot[rel] = ("symlink", os.readlink(path), 0o777)
        elif path.is_file():
            snapshot[rel] = (
                "file",
                hashlib.sha256(path.read_bytes()).digest(),
                stat.S_IMODE(os.stat(path).st_mode),
            )
    return snapshot


@requires("ops.uninstall")
def test_uninstall_preserves_vault_and_cleans_hosts(driver, isolated_home: Path, driver_factory) -> None:
    vault = driver.vault()
    (vault / "skills" / "demo-skill").mkdir(parents=True, exist_ok=True)
    (vault / "skills" / "demo-skill" / "SKILL.md").write_text(
        "---\nname: demo-skill\ndescription: Demo\n---\n\n# demo\n"
    )
    (vault / "knowledge" / "team").mkdir(parents=True, exist_ok=True)
    (vault / "knowledge" / "team" / "doc.md").write_text("# Team Doc\n\nContent.\n")
    (vault / "instructions").mkdir(parents=True, exist_ok=True)
    (vault / "instructions" / "global.md").write_text("global rule\n")
    assert driver.cli("secret", "set", "keep_secret", "--stdin", "--json", stdin="keep-secret-value").exit_code == 0

    for rel in (".claude", ".codex", ".gemini/config", ".cursor", ".config/opencode"):
        (isolated_home / rel).mkdir(parents=True, exist_ok=True)
    hand_claude = isolated_home / ".claude" / "skills" / "hand-written"
    hand_claude.mkdir(parents=True, exist_ok=True)
    (hand_claude / "SKILL.md").write_text("# user skill\n")
    claude_json = isolated_home / ".claude.json"
    claude_json.write_text(json.dumps({"theme": "dark", "mcpServers": {"other": {"command": "other"}}}))
    codex_toml = isolated_home / ".codex" / "config.toml"
    codex_toml.write_text('# keep comment\n[mcp_servers.other]\ncommand = "other"\n')
    (isolated_home / ".gemini" / "config" / "mcp_config.json").write_text(
        json.dumps({"mcpServers": {"other": {"command": "other-antigravity"}}})
    )
    (isolated_home / ".cursor" / "mcp.json").write_text(
        json.dumps({"mcpServers": {"other": {"command": "other-cursor"}}})
    )
    (isolated_home / ".config" / "opencode" / "opencode.json").write_text(
        json.dumps({"mcp": {"other": {"type": "local", "command": ["other"]}}})
    )
    original_claude_md = "my claude rules\n"
    original_codex_md = "my codex rules\n"
    original_ag_md = "my antigravity rules\n"
    original_op_md = "my opencode rules\n"
    (isolated_home / ".claude" / "CLAUDE.md").write_text(original_claude_md)
    (isolated_home / ".codex" / "AGENTS.md").write_text(original_codex_md)
    (isolated_home / ".gemini" / "config" / "AGENTS.md").write_text(original_ag_md)
    (isolated_home / ".config" / "opencode" / "AGENTS.md").write_text(original_op_md)

    zshrc = isolated_home / ".zshrc"
    zshrc.write_text(
        "export KEEP_ME=1\n"
        'export PATH="$HOME/.coffer-v2/bin:$PATH" # Added by Coffer installer\n'
    )
    os.chmod(zshrc, 0o600)
    warp_dir = isolated_home / ".warp" / "launch_configurations"
    warp_dir.mkdir(parents=True, exist_ok=True)
    (warp_dir / "coffer-demo.yaml").write_text("name: coffer-demo\n")
    (warp_dir / "other.yaml").write_text("name: other\n")

    launch_dir = isolated_home / "Library" / "LaunchAgents"
    launch_dir.mkdir(parents=True, exist_ok=True)
    unrelated = launch_dir / "com.example.unrelated.plist"
    unrelated.write_text("<plist><dict></dict></plist>")

    assert driver.cli("service", "install", "--json").exit_code == 0
    synced = driver.cli("agents", "sync", "--json")
    assert synced.exit_code == 0, synced.stderr
    assert (isolated_home / ".claude" / "skills" / "demo-skill").is_symlink()
    assert "<!-- coffer:global:start -->" in (isolated_home / ".codex" / "AGENTS.md").read_text()
    assert "coffer" in json.loads(claude_json.read_text())["mcpServers"]

    before = _tree_snapshot(isolated_home)
    dry = driver.cli("uninstall", "--dry-run", "--json")
    assert dry.exit_code == 0, dry.stderr
    dry_json = dry.json()
    assert dry_json["dry_run"] is True
    assert dry_json["actions"]
    assert dry_json["preserved"]
    assert _tree_snapshot(isolated_home) == before

    missing_yes = driver.cli("uninstall", "--json")
    assert missing_yes.exit_code != 0
    assert "confirmation_required" in missing_yes.stderr

    result = driver.cli("uninstall", "--yes", "--json")
    assert result.exit_code == 0, result.stderr
    report = result.json()
    assert report["dry_run"] is False
    assert not (isolated_home / ".claude" / "skills" / "demo-skill").exists()
    assert not (isolated_home / ".claude" / "skills" / "coffer-guide").exists()
    assert (hand_claude / "SKILL.md").read_text() == "# user skill\n"
    assert not list((isolated_home / ".codex" / "skills").glob("coffer-guide")) if (isolated_home / ".codex" / "skills").exists() else True
    claude_after = json.loads(claude_json.read_text())
    assert claude_after["theme"] == "dark" and "other" in claude_after["mcpServers"]
    assert "coffer" not in claude_after["mcpServers"]
    codex_text = codex_toml.read_text()
    assert "# keep comment" in codex_text and 'command = "other"' in codex_text
    assert "mcp_servers.coffer" not in codex_text
    for rel, original in (
        (".claude/CLAUDE.md", original_claude_md),
        (".codex/AGENTS.md", original_codex_md),
        (".gemini/config/AGENTS.md", original_ag_md),
        (".config/opencode/AGENTS.md", original_op_md),
    ):
        text = (isolated_home / rel).read_text()
        assert text.startswith(original)
        assert "<!-- coffer:global:start -->" not in text
    zsh_after = zshrc.read_text()
    assert "export KEEP_ME=1" in zsh_after
    assert "Added by Coffer installer" not in zsh_after
    assert ".coffer-v2/bin" not in zsh_after
    assert stat.S_IMODE(os.stat(zshrc).st_mode) == 0o600
    assert not (warp_dir / "coffer-demo.yaml").exists()
    assert (warp_dir / "other.yaml").exists()
    assert not (isolated_home / ".coffer-v2" / "bin").exists()
    assert not (launch_dir / "dev.coffer.v2.daemon.plist").exists()
    assert unrelated.exists()
    assert (vault / "instructions" / "global.md").read_text() == "global rule\n"
    assert (vault / "secrets" / "keep_secret.enc").exists()
    assert (isolated_home / ".coffer-v2" / "local" / "master.key").exists()
    assert any("vault" in p for p in report["preserved"])

    purge = driver.cli("uninstall", "--purge-vault", "--yes", "--json")
    assert purge.exit_code == 0, purge.stderr
    assert purge.json()["purge_vault"] is True
    assert not (isolated_home / ".coffer-v2").exists()


@requires("ops.system_notify")
def test_system_notify_cli_and_dedup(driver) -> None:
    first = driver.cli(
        "notify", "--system", "--title", "Alert", "--text", "Channel down",
        "--key", "ch-down", "--json",
    )
    assert first.exit_code == 0, first.stderr
    first_json = first.json()
    assert first_json == {"accepted": True, "deduped": False, "delivered_to_gui": False}

    repeat = driver.cli(
        "notify", "--system", "--title", "Alert", "--text", "Channel down",
        "--key", "ch-down", "--json",
    )
    assert repeat.exit_code == 0
    assert repeat.json()["accepted"] is True and repeat.json()["deduped"] is True

    resolved = driver.cli(
        "notify", "--system", "--title", "Alert", "--text", "Channel recovered",
        "--key", "ch-down", "--resolved", "--json",
    )
    assert resolved.exit_code == 0
    assert resolved.json()["accepted"] is True and resolved.json()["deduped"] is False
    again = driver.cli(
        "notify", "--system", "--title", "Alert", "--text", "Channel down",
        "--key", "ch-down", "--json",
    )
    assert again.exit_code == 0 and again.json()["deduped"] is False

    no_key_1 = driver.cli("notify", "--system", "--title", "One", "--text", "No key", "--json")
    no_key_2 = driver.cli("notify", "--system", "--title", "One", "--text", "No key", "--json")
    assert no_key_1.exit_code == 0 and no_key_2.exit_code == 0
    assert no_key_1.json()["deduped"] is False and no_key_2.json()["deduped"] is False

    # SSE subscriber increases delivered_to_gui and receives the system_notification event.
    sock_path = driver.vault().parent / "run" / "daemon.sock"
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.settimeout(5.0)
    sock.connect(str(sock_path))
    sock.sendall(
        b"GET /v1/events HTTP/1.1\r\nHost: localhost\r\nAccept: text/event-stream\r\n\r\n"
    )
    header_buf = b""
    deadline = time.monotonic() + 3.0
    while b"\r\n\r\n" not in header_buf and time.monotonic() < deadline:
        chunk = sock.recv(1024)
        if not chunk:
            break
        header_buf += chunk
    assert b"text/event-stream" in header_buf
    keepalive = header_buf
    deadline = time.monotonic() + 3.0
    while b": keepalive" not in keepalive and time.monotonic() < deadline:
        try:
            chunk = sock.recv(4096)
        except socket.timeout:
            break
        if not chunk:
            break
        keepalive += chunk
    assert b": keepalive" in keepalive
    gui = driver.cli(
        "notify", "--system", "--title", "Live", "--text", "Pushed to GUI",
        "--key", "sse-key", "--json",
    )
    assert gui.exit_code == 0 and gui.json()["delivered_to_gui"] is True
    received = header_buf
    deadline = time.monotonic() + 3.0
    while b"system_notification" not in received and time.monotonic() < deadline:
        try:
            chunk = sock.recv(4096)
        except socket.timeout:
            break
        if not chunk:
            break
        received += chunk
    sock.close()
    text = received.decode("utf-8", errors="replace")
    assert "event: system_notification" in text
    assert "Pushed to GUI" in text
