"""C3: five-host manifest sync/status, global.md delivery, legacy cleanup and unsync."""

from __future__ import annotations

import json
import tomllib
from pathlib import Path

import pytest

from capabilities import requires


def _skill(root: Path, name: str, description: str = "Demo skill") -> Path:
    root.mkdir(parents=True, exist_ok=True)
    (root / "SKILL.md").write_text(
        f"---\nname: {name}\ndescription: {description}\n---\n\n# {name}\n"
    )
    return root


def _setup_hosts(isolated_home: Path, vault: Path) -> dict[str, bytes]:
    for rel in (".claude", ".codex", ".gemini/config", ".cursor", ".config/opencode"):
        (isolated_home / rel).mkdir(parents=True, exist_ok=True)
    # Hand-written skills that must never be overwritten/deleted.
    claude_hand = isolated_home / ".claude" / "skills" / "hand-written"
    claude_hand.mkdir(parents=True, exist_ok=True)
    (claude_hand / "SKILL.md").write_text("# hand written claude\n")
    codex_hand = isolated_home / ".codex" / "skills" / "user-hand"
    codex_hand.mkdir(parents=True, exist_ok=True)
    (codex_hand / "SKILL.md").write_text("# hand written codex\n")

    # Pre-existing configs with non-Coffer entries and comments.
    claude_json = isolated_home / ".claude.json"
    claude_json.write_text(
        json.dumps({"theme": "dark", "mcpServers": {"other": {"command": "other-cli"}}}, indent=2)
        + "\n"
    )
    codex_toml = isolated_home / ".codex" / "config.toml"
    codex_toml.write_text(
        "# keep this comment\n"
        'approval_policy = "on-request"\n\n'
        "[mcp_servers.other]\n"
        'command = "other-codex-mcp"\n'
    )
    (isolated_home / ".gemini" / "config" / "mcp_config.json").write_text(
        json.dumps({"mcpServers": {"other": {"command": "other-antigravity"}}}) + "\n"
    )
    (isolated_home / ".cursor" / "mcp.json").write_text(
        json.dumps({"mcpServers": {"other": {"command": "other-cursor"}}}) + "\n"
    )
    (isolated_home / ".config" / "opencode" / "opencode.json").write_text(
        json.dumps({"mcp": {"other": {"type": "local", "command": ["other-opencode"]}}}) + "\n"
    )

    originals = {
        "claude": "my claude rules\n",
        "codex": "my codex rules\n",
        "antigravity": "my antigravity rules\n",
        "opencode": "my opencode rules\n",
    }
    (isolated_home / ".claude" / "CLAUDE.md").write_text(originals["claude"])
    (isolated_home / ".codex" / "AGENTS.md").write_text(originals["codex"])
    (isolated_home / ".gemini" / "config" / "AGENTS.md").write_text(originals["antigravity"])
    (isolated_home / ".config" / "opencode" / "AGENTS.md").write_text(originals["opencode"])

    # Legacy Coffer symlinks that sync must smoothly remove.
    (isolated_home / ".codex" / "skills" / "old-demo-link").symlink_to(
        vault / "skills" / "demo-skill"
    )
    (isolated_home / ".gemini" / "skills").mkdir(parents=True, exist_ok=True)
    (isolated_home / ".gemini" / "skills" / "old-antigravity-link").symlink_to(
        vault / "skills" / "demo-skill"
    )
    return {k: v.encode() for k, v in originals.items()}


@requires(
    "agents.five_hosts",
    "agents.global_instructions",
    "agents.unsync",
)
def test_agents_five_hosts_global_delivery_and_lossless_unsync(
    driver, isolated_home: Path
) -> None:
    vault = driver.vault()
    _skill(vault / "skills" / "demo-skill", "demo-skill", "Demo for hosts")
    kb = vault / "knowledge" / "demo"
    kb.mkdir(parents=True, exist_ok=True)
    (kb / "README.md").write_text("# Demo\n")
    (kb / "guide.md").write_text("# Demo Guide\nHelpful content.\n")
    instructions = vault / "instructions"
    instructions.mkdir(parents=True, exist_ok=True)
    global_md = instructions / "global.md"
    global_md.write_text("global rule line\nsecond rule\n")
    originals = _setup_hosts(isolated_home, vault)

    before = driver.cli("agents", "status", "--json")
    assert before.exit_code == 0, before.stderr
    before_data = before.json()
    assert len(before_data["agents"]) == 5
    assert all(a["installed"] for a in before_data["agents"])

    synced = driver.cli("agents", "sync", "--json")
    assert synced.exit_code == 0, synced.stderr
    sync_data = synced.json()
    by_id = {a["id"]: a for a in sync_data["agents"]}
    assert set(by_id) == {"claude", "codex", "antigravity", "cursor", "opencode"}
    assert by_id["claude"]["synced_skills"] >= 2
    assert by_id["claude"]["mcp_status"] == "synced"
    assert by_id["claude"]["global_instructions_status"] == "synced"
    assert by_id["cursor"]["global_instructions_status"] == "unsupported"
    assert any(
        "old-demo-link" in path for path in sync_data["migrated_legacy_links"]
    )
    assert any(
        "old-antigravity-link" in path for path in sync_data["migrated_legacy_links"]
    )

    # Skills delivered to canonical dirs, guide included, handwritten dirs untouched.
    claude_skills = isolated_home / ".claude" / "skills"
    assert (claude_skills / "demo-skill").is_symlink()
    assert (claude_skills / "coffer-guide").is_symlink()
    assert (claude_skills / "hand-written" / "SKILL.md").read_text() == "# hand written claude\n"
    shared = isolated_home / ".agents" / "skills"
    assert (shared / "demo-skill").is_symlink()
    assert (shared / "coffer-guide").is_symlink()
    ag_skills = isolated_home / ".gemini" / "config" / "skills"
    assert (ag_skills / "demo-skill").is_symlink()
    assert not (isolated_home / ".codex" / "skills" / "old-demo-link").exists()
    assert not (isolated_home / ".gemini" / "skills" / "old-antigravity-link").exists()
    assert (isolated_home / ".codex" / "skills" / "user-hand" / "SKILL.md").read_text() == "# hand written codex\n"
    guide_text = (vault / "skills" / "coffer-guide" / "SKILL.md").read_text()
    assert "coffer kb search" in guide_text
    assert "coffer__kb_search" in guide_text
    assert "Demo Guide" in guide_text

    # MCP gateway entries injected preserving other servers and comments.
    claude_cfg = json.loads((isolated_home / ".claude.json").read_text())
    assert claude_cfg["theme"] == "dark"
    assert "other" in claude_cfg["mcpServers"]
    assert claude_cfg["mcpServers"]["coffer"]["args"] == ["mcp-shim", "--agent", "claude"]
    codex_text = (isolated_home / ".codex" / "config.toml").read_text()
    assert "# keep this comment" in codex_text
    parsed_codex = tomllib.loads(codex_text)
    assert parsed_codex["mcp_servers"]["other"]["command"] == "other-codex-mcp"
    assert parsed_codex["mcp_servers"]["coffer"]["tool_timeout_sec"] == 86400
    antigravity_cfg = json.loads((isolated_home / ".gemini" / "config" / "mcp_config.json").read_text())
    assert "other" in antigravity_cfg["mcpServers"]
    assert antigravity_cfg["mcpServers"]["coffer"]["timeoutSeconds"] == 86400
    cursor_cfg = json.loads((isolated_home / ".cursor" / "mcp.json").read_text())
    assert "other" in cursor_cfg["mcpServers"]
    assert "coffer" in cursor_cfg["mcpServers"]
    opencode_cfg = json.loads((isolated_home / ".config" / "opencode" / "opencode.json").read_text())
    assert "other" in opencode_cfg["mcp"]
    assert opencode_cfg["mcp"]["coffer"]["type"] == "local"
    assert opencode_cfg["mcp"]["coffer"]["command"][1] == "mcp-shim"

    # global.md controlled blocks: Claude reference path vs inline copies.
    claude_md = (isolated_home / ".claude" / "CLAUDE.md").read_text()
    assert claude_md.startswith("my claude rules\n")
    assert "@~/.coffer-v2/vault/instructions/global.md" in claude_md
    assert "<!-- coffer:global:start -->" in claude_md
    for rel, original in (
        (".codex/AGENTS.md", originals["codex"]),
        (".gemini/config/AGENTS.md", originals["antigravity"]),
        (".config/opencode/AGENTS.md", originals["opencode"]),
    ):
        text = (isolated_home / rel).read_text()
        assert text.encode().startswith(original)
        assert "global rule line" in text and "second rule" in text
    assert not (isolated_home / ".cursor" / "AGENTS.md").exists()

    # Second sync is byte-idempotent.
    tracked = [
        isolated_home / ".claude.json",
        isolated_home / ".codex" / "config.toml",
        isolated_home / ".gemini" / "config" / "mcp_config.json",
        isolated_home / ".cursor" / "mcp.json",
        isolated_home / ".config" / "opencode" / "opencode.json",
        isolated_home / ".claude" / "CLAUDE.md",
        isolated_home / ".codex" / "AGENTS.md",
        isolated_home / ".gemini" / "config" / "AGENTS.md",
        isolated_home / ".config" / "opencode" / "AGENTS.md",
    ]
    snapshot = {str(p): p.read_bytes() for p in tracked}
    again = driver.cli("agents", "sync", "--json")
    assert again.exit_code == 0, again.stderr
    for path in tracked:
        assert path.read_bytes() == snapshot[str(path)], path

    # Status reports all synced, no drift.
    status = driver.cli("agents", "status", "--json")
    assert status.exit_code == 0, status.stderr
    status_data = status.json()
    assert all(a["mcp_status"] == "synced" for a in status_data["agents"])
    assert all(a["drift_count"] == 0 for a in status_data["agents"])
    assert all(
        a["global_instructions_status"] == "synced"
        for a in status_data["agents"]
        if a["id"] != "cursor"
    )
    assert status_data["global_md"]["line_count"] == 2
    assert status_data["global_md"]["too_long"] is False

    # > 80 lines warns but does not block delivery.
    long_global = "\n".join(f"rule {i}" for i in range(1, 86)) + "\n"
    global_md.write_text(long_global)
    long_sync = driver.cli("agents", "sync", "--json")
    assert long_sync.exit_code == 0, long_sync.stderr
    long_data = long_sync.json()
    assert long_data["global_md"]["too_long"] is True
    assert any("global_md_too_long" in w for w in long_data["warnings"])
    assert "rule 85" in (isolated_home / ".codex" / "AGENTS.md").read_text()
    lint = driver.cli("kb", "lint", "--json")
    assert any(f["kind"] == "global_md_too_long" for f in lint.json()["findings"])
    # Restore short global.md and sync.
    global_md.write_text("global rule line\nsecond rule\n")
    assert driver.cli("agents", "sync", "--json").exit_code == 0

    # Corrupted markers are refused and reported as malformed.
    codex_agents = isolated_home / ".codex" / "AGENTS.md"
    intact_codex = codex_agents.read_bytes()
    malformed = b"my codex rules\n<!-- coffer:global:start -->\nmissing end\n"
    codex_agents.write_bytes(malformed)
    malformed_sync = driver.cli("agents", "sync", "--json")
    assert malformed_sync.exit_code == 0, malformed_sync.stderr
    assert any("malformed" in w.lower() for w in malformed_sync.json()["warnings"])
    assert codex_agents.read_bytes() == malformed
    bad_status = driver.cli("agents", "status", "--agent", "codex", "--json").json()
    assert bad_status["agents"][0]["global_instructions_status"] == "malformed"
    codex_agents.write_bytes(intact_codex)

    # Disabling a host unsyncs that host only while shared links remain for others.
    disabled = driver.cli("agents", "disable", "cursor", "--json")
    assert disabled.exit_code == 0, disabled.stderr
    cursor_cfg = json.loads((isolated_home / ".cursor" / "mcp.json").read_text())
    assert "coffer" not in cursor_cfg["mcpServers"]
    assert "other" in cursor_cfg["mcpServers"]
    assert (shared / "demo-skill").is_symlink()
    status_cursor = driver.cli("agents", "status", "--agent", "cursor", "--json").json()
    assert status_cursor["agents"][0]["enabled"] is False
    assert driver.cli("agents", "enable", "cursor", "--json").exit_code == 0
    assert driver.cli("agents", "sync", "--json").exit_code == 0

    # Full unsync: Coffer artifacts removed, user content preserved byte-for-byte.
    unsynced = driver.cli("agents", "unsync", "--json")
    assert unsynced.exit_code == 0, unsynced.stderr
    unsync_data = unsynced.json()
    assert unsync_data["removed_skills"]
    assert not any((shared / name).is_symlink() for name in ("demo-skill", "coffer-guide"))
    assert not (claude_skills / "demo-skill").exists()
    assert not (claude_skills / "coffer-guide").exists()
    assert (claude_skills / "hand-written" / "SKILL.md").read_text() == "# hand written claude\n"
    assert (isolated_home / ".codex" / "skills" / "user-hand" / "SKILL.md").read_text() == "# hand written codex\n"
    # Instruction files restored exactly.
    assert (isolated_home / ".claude" / "CLAUDE.md").read_bytes() == originals["claude"]
    assert (isolated_home / ".codex" / "AGENTS.md").read_bytes() == originals["codex"]
    assert (isolated_home / ".gemini" / "config" / "AGENTS.md").read_bytes() == originals["antigravity"]
    assert (isolated_home / ".config" / "opencode" / "AGENTS.md").read_bytes() == originals["opencode"]
    # MCP coffer entries removed while user entries remain.
    claude_cfg = json.loads((isolated_home / ".claude.json").read_text())
    assert claude_cfg["theme"] == "dark"
    assert "other" in claude_cfg["mcpServers"] and "coffer" not in claude_cfg["mcpServers"]
    assert "other-codex-mcp" in (isolated_home / ".codex" / "config.toml").read_text()
    assert "[mcp_servers.coffer]" not in (isolated_home / ".codex" / "config.toml").read_text()
    for path in (
        isolated_home / ".gemini" / "config" / "mcp_config.json",
        isolated_home / ".cursor" / "mcp.json",
    ):
        cfg = json.loads(path.read_text())
        assert "other" in cfg["mcpServers"] and "coffer" not in cfg["mcpServers"]
    opencode_after = json.loads((isolated_home / ".config" / "opencode" / "opencode.json").read_text())
    assert "other" in opencode_after["mcp"] and "coffer" not in opencode_after["mcp"]
    # Idempotent second unsync.
    again_unsync = driver.cli("agents", "unsync", "--json")
    assert again_unsync.exit_code == 0, again_unsync.stderr
    assert again_unsync.json()["removed_skills"] == []
    assert again_unsync.json()["removed_mcp"] == []
    assert again_unsync.json()["removed_global_blocks"] == []
