"""C4: non-destructive v1 → v2 migration roundtrip with synthetic Fernet fixtures."""

from __future__ import annotations

import base64
import hashlib
import hmac
import json
import os
import sqlite3
import struct
import subprocess
import time
from pathlib import Path

from capabilities import requires


def _fernet_encrypt(key: bytes, plaintext: bytes) -> str:
    signing, encryption = key[:16], key[16:]
    iv = os.urandom(16)
    pad = 16 - (len(plaintext) % 16)
    padded = plaintext + bytes([pad]) * pad
    proc = subprocess.run(
        [
            "openssl", "enc", "-aes-128-cbc",
            "-K", encryption.hex(), "-iv", iv.hex(), "-nopad",
        ],
        input=padded,
        capture_output=True,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"openssl failed: {proc.stderr!r}")
    body = b"\x80" + struct.pack(">Q", int(time.time())) + iv + proc.stdout
    tag = hmac.new(signing, body, hashlib.sha256).digest()
    return base64.urlsafe_b64encode(body + tag).decode()


def _snapshot(root: Path) -> dict[str, tuple[int, str]]:
    out: dict[str, tuple[int, str]] = {}
    for path in sorted(root.rglob("*")):
        if path.is_file():
            rel = str(path.relative_to(root))
            out[rel] = (
                path.stat().st_mtime_ns,
                hashlib.sha256(path.read_bytes()).hexdigest(),
            )
    return out


def _write_secret(source: Path, key: bytes, old_ref: str, value: str, envelope: bool) -> None:
    path = source / "vault" / "secret" / f"{old_ref}.enc"
    path.parent.mkdir(parents=True, exist_ok=True)
    if envelope:
        payload = b"\x00coffer-secret-v1\n" + json.dumps({"ref": old_ref, "v": value}).encode()
    else:
        payload = value.encode()
    path.write_text(_fernet_encrypt(key, payload) + "\n")


def _build_fixture(source: Path) -> tuple[bytes, dict[str, str], dict[str, bytes]]:
    key = bytes([0x11] * 16 + [0x22] * 16)
    source.mkdir(parents=True, exist_ok=True)
    (source / "master.key").write_text(base64.urlsafe_b64encode(key).decode())

    hex1 = "0123456789abcdef0123456789abcdef"
    hex3 = "fedcba9876543210fedcba9876543210"
    old1 = f"secret/{hex1}"
    old2 = "channel/seatalk/app-secret"
    old3 = f"secret/{hex3}"
    expected = {
        old1: "jira-live-token-value-123",
        old2: "seatalk-app-secret-value-456",
        old3: "raw-plain-secret-value-789",
    }
    _write_secret(source, key, old1, expected[old1], envelope=True)
    _write_secret(source, key, old2, expected[old2], envelope=True)
    _write_secret(source, key, old3, expected[old3], envelope=False)

    notes_dir = source / "vault" / "state" / "secret-notes"
    notes_dir.mkdir(parents=True, exist_ok=True)
    (notes_dir / "notes.json").write_text(
        json.dumps({old1: {"label": "Jira Live", "description": "Jira API token"}})
    )

    provider_dir = source / "vault" / "resources" / "provider"
    provider_dir.mkdir(parents=True, exist_ok=True)
    (provider_dir / "corp.json").write_text(
        json.dumps(
            {
                "name": "corp",
                "config": {
                    "protocol": "anthropic",
                    "base_url": "http://127.0.0.1:9",
                    "secret_ref": f"secret://{old1}",
                    "models": ["deepseek-v3"],
                    "tier_models": {"deepseek-v3": 200000},
                    "transcribe_default": False,
                },
            }
        )
    )
    mcp_dir = source / "vault" / "resources" / "mcp_server"
    mcp_dir.mkdir(parents=True, exist_ok=True)
    (mcp_dir / "jira.json").write_text(
        json.dumps(
            {
                "name": "jira",
                "transport": {
                    "type": "stdio",
                    "command": "npx",
                    "args": ["-y", "mcp-jira"],
                    "env": {"NODE_ENV": "production"},
                    "secret_refs": {"JIRA_TOKEN": old1},
                    "cwd": "/tmp",
                },
                "timeout": 30,
                "disabled_tools": ["jira_delete"],
            }
        )
    )
    channel_dir = source / "local" / "resources" / "channel"
    channel_dir.mkdir(parents=True, exist_ok=True)
    (channel_dir / "seatalk.json").write_text(
        json.dumps(
            {
                "app_id": "app-123",
                "app_secret_ref": f"secret://{old2}",
                "default_agent": "claude",
                "require_mention": True,
                "directories": ["/tmp/work"],
                "direct_reply_style": "brief",
                "group_reply_style": "concise",
            }
        )
    )
    (source / "local" / "channel-peers.json").write_text(
        json.dumps(
            {
                "seatalk": [
                    {
                        "chat_id": "chat-1",
                        "sender_id": "user-1",
                        "display_name": "Alice",
                        "paired_at": 1700000000,
                    }
                ]
            }
        )
    )

    (source / "vault" / "skills" / "demo" / "scripts").mkdir(parents=True, exist_ok=True)
    (source / "vault" / "skills" / "demo" / "SKILL.md").write_text(
        "---\nname: demo\ndescription: Demo skill\n---\n\n# demo\n"
    )
    (source / "vault" / "skills" / "demo" / "scripts" / "run.sh").write_text("echo hi\n")
    pycache = source / "vault" / "skills" / "demo" / "__pycache__"
    pycache.mkdir(parents=True, exist_ok=True)
    (pycache / "x.pyc").write_bytes(b"pyc")
    (source / "vault" / "skills" / "demo" / ".DS_Store").write_bytes(b"ds")

    kb = source / "vault" / "knowledge" / "team"
    kb.mkdir(parents=True, exist_ok=True)
    (kb / "README.md").write_text("# Team\n")
    (kb / "doc.md").write_text("# Team Doc\n\nUseful knowledge.\n")
    (kb / "legacy.md").write_text(
        "---\ntitle: Legacy\nverified: 2026-12-01\n---\n# Legacy\n\nOld field.\n"
    )

    whitelist = {
        "instructions/global.md": b"workflow global rules\n",
        "adapters/claude.md": b"adapter notes\n",
        "shared/common.md": b"shared notes\n",
        "tools/check_knowledge.py": b"print('lint')\n",
        "evals/cases.jsonl": b'{"id": 1}\n',
        "backup/manifest.txt": b"backup manifest\n",
        ".gitignore": b".DS_Store\n__pycache__/\n",
    }
    for rel, content in whitelist.items():
        target = source / "vault" / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(content)
    (source / "vault" / "backup" / "work.sql").write_text("-- v1 work backup\n")

    (source / "vault" / "memory").mkdir(parents=True, exist_ok=True)
    (source / "vault" / "memory" / "old.md").write_text("memory should be skipped\n")
    (source / "vault" / "machines").mkdir(parents=True, exist_ok=True)
    (source / "vault" / "machines" / "m1.json").write_text("{}")
    (source / "vault" / "manifest.json").write_text('{"schema_version": 3}')
    (source / "daemon-config.json").write_text('{"features": {"knowledge": true}}')
    (source / "local" / "secret" / "proxy-token").mkdir(parents=True, exist_ok=True)
    (source / "local" / "secret" / "proxy-token" / "a.enc").write_text("skip")

    http_tools = source / "vault" / "http-tools"
    http_tools.mkdir(parents=True, exist_ok=True)
    (http_tools / "demo.toml").write_text(
        '[group]\nname = "demo"\ndefault_env = "test"\n\n'
        '[env.test]\nbase_url = "http://127.0.0.1:9"\n'
        f'auth = {{ type = "bearer", secret = "secret://{old1}" }}\n\n'
        '[[tool]]\nname = "ping"\nmethod = "GET"\npath = "/ping"\n'
        'description = "Ping"\ninput_schema = { type = "object" }\n'
    )

    conn = sqlite3.connect(source / "runs.db")
    conn.executescript(
        """
        CREATE TABLE channel_threads (
            channel TEXT, chat_id TEXT, thread_id TEXT, conversation_id TEXT,
            agent TEXT, native_session_id TEXT, cwd TEXT, title TEXT, updated_at INTEGER
        );
        INSERT INTO channel_threads VALUES
            ('seatalk', 'chat-1', 'thread-1', 'conv-1', 'claude', 'sess-1', '/tmp', 'Active thread', 1700000000);
        CREATE TABLE audit_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER,
            actor TEXT, action TEXT, target TEXT, outcome TEXT, detail TEXT
        );
        """
    )
    conn.commit()
    conn.close()
    return key, expected, whitelist


@requires("ops.migrate_v1")
def test_migrate_from_v1_fixture_roundtrip(driver, isolated_home: Path, driver_factory) -> None:
    source = isolated_home / "v1-coffer-source"
    key, expected, whitelist = _build_fixture(source)
    migrated_home = isolated_home / "migrated-home"
    target = migrated_home / ".coffer-v2"
    source_before = _snapshot(source)

    dry = driver.cli(
        "migrate", "from-v1", "--source", str(source), "--target", str(target),
        "--dry-run", "--json",
    )
    assert dry.exit_code == 0, dry.stderr
    dry_json = dry.json()
    assert dry_json["dry_run"] is True
    assert dry_json["counts"]["secrets"] == 3
    assert not target.exists()
    assert _snapshot(source) == source_before

    keychain_target = isolated_home / "keychain-target"
    keychain = driver.cli(
        "migrate", "from-v1", "--source", str(source), "--target", str(keychain_target),
        "--target-key-mode", "keychain", "--json",
    )
    assert keychain.exit_code != 0
    assert "keychain_unavailable" in keychain.stderr
    assert not keychain_target.exists()

    overlap = driver.cli(
        "migrate", "from-v1", "--source", str(source), "--target", str(source / "nested"),
        "--json",
    )
    assert overlap.exit_code != 0
    assert "target_overlaps_source" in overlap.stderr

    migrated = driver.cli(
        "migrate", "from-v1", "--source", str(source), "--target", str(target), "--json"
    )
    assert migrated.exit_code == 0, migrated.stderr
    report = migrated.json()
    assert report["dry_run"] is False
    assert _snapshot(source) == source_before
    assert report["counts"]["providers"] == 1
    assert report["counts"]["mcp_servers"] == 1
    assert report["counts"]["channels"] == 1
    assert report["counts"]["channel_peers"] == 1
    assert report["counts"]["skills"] >= 1
    assert report["counts"]["knowledge_docs"] == 3
    assert report["counts"]["active_threads_imported"] >= 1

    # Secret files are v2 CF2 frames; no dead metadata.toml; report has labels, never values.
    secrets_dir = target / "vault" / "secrets"
    names = sorted(p.name for p in secrets_dir.iterdir())
    assert names == ["channel.seatalk.app-secret.enc", "jira-live.enc"] + [
        "v1-fedcba9876543210fedcba9876543210.enc"
    ]
    assert not (secrets_dir / "metadata.toml").exists()
    report_file = target / "local" / "v1-migration-report.json"
    report_text = report_file.read_text()
    for value in expected.values():
        assert value not in report_text
        assert value not in migrated.stdout
    parsed_report = json.loads(report_text)
    mappings = {m["old_ref"]: m for m in parsed_report["secret_mappings"]}
    assert mappings["secret/0123456789abcdef0123456789abcdef"]["new_ref"] == "secret://jira-live"
    assert mappings["secret/0123456789abcdef0123456789abcdef"]["label"] == "Jira Live"
    assert mappings["secret/0123456789abcdef0123456789abcdef"]["description"] == "Jira API token"
    assert mappings["channel/seatalk/app-secret"]["new_ref"] == "secret://channel.seatalk.app-secret"
    assert (
        mappings["secret/fedcba9876543210fedcba9876543210"]["new_ref"]
        == "secret://v1-fedcba9876543210fedcba9876543210"
    )
    master_key_hex = (target / "local" / "master.key").read_text().strip()
    assert len(master_key_hex) == 64
    assert master_key_hex != key.hex()

    # Providers / MCP / channel configs rewritten and closed.
    import tomllib

    providers = tomllib.loads((target / "vault" / "providers.toml").read_text())
    provider = providers["provider"][0]
    assert provider["name"] == "corp" and provider["kind"] == "anthropic"
    assert provider["secret"] == "secret://jira-live"
    assert provider["models"] == ["deepseek-v3"]
    mcp = tomllib.loads((target / "vault" / "mcp.toml").read_text())
    server = mcp["server"][0]
    assert server["name"] == "jira" and server["transport"] == "stdio"
    assert server["env"]["JIRA_TOKEN"] == "secret://jira-live"
    assert server["env"]["NODE_ENV"] == "production"
    channels_path = target / "local" / "channels.toml"
    assert channels_path.exists()
    assert not (target / "vault" / "channels.toml").exists()
    channels = tomllib.loads(channels_path.read_text())
    channel = channels["channel"][0]
    assert channel["channel_type"] == "seatalk"
    assert channel["app_id"] == "app-123"
    assert channel["app_secret_ref"] == "secret://channel.seatalk.app-secret"
    assert channel["directories"] == ["/tmp/work"]
    peers = json.loads((target / "local" / "channel-peers.json").read_text())
    assert peers["peers"]["seatalk"][0]["display_name"] == "Alice"
    http_tool = (target / "vault" / "http-tools" / "demo.toml").read_text()
    assert "secret://jira-live" in http_tool
    assert "secret/0123456789abcdef0123456789abcdef" not in http_tool

    # Skipped memory; whitelist copied byte-for-byte; skills/knowledge copied cleanly.
    assert not (target / "vault" / "memory").exists()
    assert "vault/memory" in parsed_report["skipped"]
    # work.sql is moved out of the synced vault into local/backup.
    assert not (target / "vault" / "backup" / "work.sql").exists()
    assert (target / "local" / "backup" / "work.sql").read_text() == "-- v1 work backup\n"
    assert "vault/backup/work.sql" in parsed_report["skipped"]
    for rel, content in whitelist.items():
        assert (target / "vault" / rel).read_bytes() == content, rel
    assert (target / "vault" / "skills" / "demo" / "SKILL.md").read_bytes() == (
        source / "vault" / "skills" / "demo" / "SKILL.md"
    ).read_bytes()
    assert not (target / "vault" / "skills" / "demo" / "__pycache__").exists()
    assert not (target / "vault" / "skills" / "demo" / ".DS_Store").exists()
    assert (target / "vault" / "knowledge" / "team" / "doc.md").read_bytes() == (
        source / "vault" / "knowledge" / "team" / "doc.md"
    ).read_bytes()
    migrated_legacy = (target / "vault" / "knowledge" / "team" / "legacy.md").read_text()
    assert "verified_at: 2026-12-01" in migrated_legacy
    assert "\nverified:" not in migrated_legacy

    # runs.db migrated to current schema with imported active thread bindings.
    db = sqlite3.connect(target / "runs.db")
    assert db.execute("PRAGMA user_version").fetchone()[0] == 6
    assert db.execute("SELECT COUNT(*) FROM channel_thread_conversations").fetchone()[0] >= 1
    row = db.execute(
        "SELECT channel_uid, chat_id, thread_id, active_conversation_id FROM channel_thread_conversations"
    ).fetchone()
    assert row == ("seatalk", "chat-1", "thread-1", "conv-1")
    remote = db.execute(
        "SELECT agent, native_session_id, title FROM remote_sessions WHERE id='conv-1'"
    ).fetchone()
    assert remote == ("claude", "sess-1", "Active thread")
    db.close()

    # Non-empty target is refused.
    again = driver.cli(
        "migrate", "from-v1", "--source", str(source), "--target", str(target), "--json"
    )
    assert again.exit_code != 0 and "target_not_empty" in again.stderr

    # Migrated target boots a real v2 daemon and lists all migrated secrets.
    with driver_factory.start(migrated_home) as migrated_daemon:
        listed = migrated_daemon.cli("secret", "list", "--json")
        assert listed.exit_code == 0, listed.stderr
        secrets = set(listed.json()["secrets"])
        assert secrets == {
            "secret://jira-live",
            "secret://channel.seatalk.app-secret",
            "secret://v1-fedcba9876543210fedcba9876543210",
        }
        doctor = migrated_daemon.cli("doctor", "--json")
        assert doctor.exit_code == 0 and doctor.json()["home_dir"] == str(target)
