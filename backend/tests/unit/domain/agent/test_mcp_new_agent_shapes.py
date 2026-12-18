"""Coffer's MCP entry in the OpenCode command-array shape (spec
agent-registry/opencode "Install Coffer's MCP entry into opencode.json as a local command")."""

from __future__ import annotations

import json

from coffer.domain.agent.config_files import ConfigFileFormat
from coffer.domain.agent.mcp_entries import parse_entries, remove_entry
from coffer.domain.agent.mcp_injection import McpEntryStyle
from coffer.domain.agent.mcp_install import (
    apply_install,
    desired_entry,
    installed_agent_uid,
    installed_entry,
    is_installed,
)

SHIM = "/Applications/Coffer.app/Contents/MacOS/coffer-mcp-shim"
JSON = ConfigFileFormat.JSON


# --- OpenCode -----------------------------------------------------------------


def _opencode_install(text: str) -> str:
    return apply_install(
        JSON,
        text,
        SHIM,
        container_key="mcp",
        entry_style=McpEntryStyle.COMMAND_ARRAY,
        agent_uid="u1",
    )


def test_opencode_entry_is_a_typed_command_array() -> None:
    out = json.loads(_opencode_install('{"model": "anthropic/x"}'))
    assert out["model"] == "anthropic/x"
    assert out["mcp"]["coffer"] == {"type": "local", "command": [SHIM, "--agent-uid", "u1"]}


def test_opencode_entry_reads_back_like_a_command_map() -> None:
    text = _opencode_install("")
    assert is_installed(JSON, text, container_key="mcp")
    assert installed_entry(JSON, text, container_key="mcp") == desired_entry(SHIM, "u1")
    assert installed_agent_uid(JSON, text, container_key="mcp") == "u1"


def test_opencode_lists_both_v1_and_v2_servers() -> None:
    text = json.dumps(
        {
            "mcp": {
                "old": {"type": "local", "command": ["npx", "old"], "enabled": False},
                "servers": {"new": {"type": "remote", "url": "https://x/mcp"}},
            }
        }
    )
    entries = {e.name: e for e in parse_entries(JSON, text, source="config", container_key="mcp")}
    assert set(entries) == {"old", "new"}
    assert entries["old"].command == "npx" and entries["old"].args == ("old",)
    assert entries["old"].enabled is False
    assert entries["new"].transport == "http"


def test_opencode_removes_a_v2_server() -> None:
    text = json.dumps({"mcp": {"servers": {"new": {"type": "local", "command": ["a"]}}}})
    after = json.loads(remove_entry(JSON, text, "new", container_key="mcp"))
    assert after == {"mcp": {"servers": {}}}
