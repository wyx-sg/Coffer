"""C2 extras: MCP prompts/resources, per-tool policy (enable/reach/risk) and secret admin."""

from __future__ import annotations

import json

import httpx
import pytest

from capabilities import requires
from fakes.mcp_server import FakeHttpMcpServer


def _uds(driver) -> httpx.Client:
    sock = driver.vault().parent / "run" / "daemon.sock"
    transport = httpx.HTTPTransport(uds=str(sock))
    return httpx.Client(transport=transport, base_url="http://localhost", timeout=10.0)


@requires("gateway.mcp_http", "gateway.unified_search_call")
def test_mcp_prompts_resources_and_tool_policy(driver, isolated_home) -> None:
    if getattr(driver, "name", None) != "v2":
        pytest.skip("v2 MCP extras fixture")
    config = {
        "tools": [
            {
                "name": "read_item",
                "description": "Read one item",
                "annotations": {"readOnlyHint": True},
                "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}},
                "behavior": {"kind": "ok", "result": {"ok": True}},
            },
            {
                "name": "write_item",
                "description": "Write one item",
                "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}},
                "behavior": {"kind": "ok", "result": {"ok": True}},
            },
        ],
        "prompts": [
            {"name": "triage", "description": "Triage prompt", "arguments": [{"name": "issue"}]}
        ],
        "resources": [
            {
                "uri": "doc://handbook",
                "name": "handbook",
                "mimeType": "text/plain",
                "text": "handbook body",
            }
        ],
    }
    with FakeHttpMcpServer(config, require_session_id=False) as server:
        mcp_toml = driver.vault() / "mcp.toml"
        mcp_toml.write_text(
            '[[server]]\nname = "extra"\ntransport = "http"\n'
            f"url = {json.dumps(server.base_url + '/mcp')}\n"
        )
        listed = driver.cli("tools", "list", "--json")
        assert listed.exit_code == 0, listed.stderr
        names = {t["name"] for t in listed.json()["tools"]}
        assert {"extra:read_item", "extra:write_item"} <= names

        with _uds(driver) as http:
            prompts = http.get("/v1/mcp/extra/prompts")
            assert prompts.status_code == 200, prompts.text
            assert [p["name"] for p in prompts.json()["prompts"]] == ["triage"]
            got = http.post(
                "/v1/mcp/extra/prompts/get",
                json={"name": "triage", "arguments": {"issue": "7"}},
            )
            assert got.status_code == 200, got.text
            assert got.json()["result"]["messages"]
            resources = http.get("/v1/mcp/extra/resources")
            assert resources.status_code == 200, resources.text
            assert resources.json()["resources"][0]["uri"] == "doc://handbook"
            read = http.post(
                "/v1/mcp/extra/resources/read", json={"uri": "doc://handbook"}
            )
            assert read.status_code == 200, read.text
            assert read.json()["result"]["contents"][0]["text"] == "handbook body"

            # Per-tool agent reach restricts search and calls for named agents.
            reach = http.post(
                "/v1/tools/extra:read_item/policy", json={"reach": ["claude"]}
            )
            assert reach.status_code == 200, reach.text
            assert reach.json()["policy"]["tool_reach"]["extra:read_item"] == ["claude"]
            claude_search = http.post(
                "/v1/tools/search",
                headers={"x-coffer-agent": "claude"},
                json={"query": "read_item", "limit": 5},
            )
            codex_search = http.post(
                "/v1/tools/search",
                headers={"x-coffer-agent": "codex"},
                json={"query": "read_item", "limit": 5},
            )
            assert any(
                h["name"] == "extra:read_item" for h in claude_search.json()["hits"]
            )
            assert all(
                h["name"] != "extra:read_item" for h in codex_search.json()["hits"]
            )
            denied = http.post(
                "/v1/tools/call",
                headers={"x-coffer-agent": "codex"},
                json={"name": "extra:read_item", "args": {}, "dry_run": True},
            )
            assert denied.status_code == 403, denied.text
            assert denied.json()["error_code"] == "tool_not_allowed_for_agent"
            allowed = http.post(
                "/v1/tools/call",
                headers={"x-coffer-agent": "claude"},
                json={"name": "extra:read_item", "args": {}, "dry_run": True},
            )
            assert allowed.status_code == 200, allowed.text

            # Disabled tools disappear from search and fail closed on call.
            disabled = http.post(
                "/v1/tools/extra:read_item/policy", json={"enabled": False}
            )
            assert disabled.status_code == 200
            assert (
                http.post(
                    "/v1/tools/call",
                    json={"name": "extra:read_item", "args": {}, "dry_run": True},
                ).json()["error_code"]
                == "tool_disabled"
            )
            hidden = http.post(
                "/v1/tools/search",
                headers={"x-coffer-agent": "claude"},
                json={"query": "read_item", "limit": 5},
            )
            assert all(h["name"] != "extra:read_item" for h in hidden.json()["hits"])
            assert (
                http.post(
                    "/v1/tools/extra:read_item/policy", json={"enabled": True}
                ).status_code
                == 200
            )

            # Risk downgrade requires a policy_downgrade approval; upgrade is immediate.
            upgrade = http.post(
                "/v1/tools/extra:read_item/risk", json={"risk": "write"}
            )
            assert upgrade.status_code == 200, upgrade.text
            assert upgrade.json()["policy"]["overrides"]["extra:read_item"] == "write"
            preview = http.post(
                "/v1/tools/call",
                json={"name": "extra:read_item", "args": {}, "dry_run": True},
            )
            assert preview.json()["risk"] == "write"

            downgrade = http.post(
                "/v1/tools/extra:write_item/risk", json={"risk": "read"}
            )
            assert downgrade.status_code == 200, downgrade.text
            body = downgrade.json()
            assert body["pending_approval"] is True
            approval_id = body["approval_id"]
            assert "extra:write_item" not in body["policy"]["overrides"]
            pending = http.get("/v1/approvals").json()["pending"]
            item = next(p for p in pending if p["id"] == approval_id)
            assert item["kind"] == "policy_downgrade"
            resolved = http.post(
                f"/v1/approvals/{approval_id}/resolve",
                json={"approved": True, "resolved_by": "tty"},
            )
            assert resolved.status_code == 200, resolved.text
            policy = http.get("/v1/tools/policy").json()
            assert policy["overrides"]["extra:write_item"] == "read"

        assert server.requests


@requires("core.secrets_crud")
def test_secret_detail_usage_and_binding_revoke(driver, isolated_home) -> None:
    if getattr(driver, "name", None) != "v2":
        pytest.skip("v2 secret admin fixture")
    secret = driver.cli(
        "secret",
        "set",
        "admin_tok",
        "--stdin",
        "--json",
        stdin="secret-value-admin",
    )
    assert secret.exit_code == 0, secret.stderr
    provider = driver.cli(
        "provider",
        "add",
        "--name",
        "corp",
        "--kind",
        "anthropic",
        "--base-url",
        "http://127.0.0.1:9",
        "--secret",
        "admin_tok",
        "--secret-value",
        "secret-value-admin",
        "--json",
    )
    assert provider.exit_code == 0, provider.stderr
    from tests.helpers import approve_pending_bindings

    assert approve_pending_bindings(driver, secret="admin_tok")
    with _uds(driver) as http:
        detail = http.get("/v1/secrets/admin_tok")
        assert detail.status_code == 200, detail.text
        parsed = detail.json()
        assert parsed["uri"] == "secret://admin_tok"
        assert parsed["bindings"] and parsed["bindings"][0]["kind"] == "provider"
        binding_id = parsed["bindings"][0]["id"]
        usage = http.get("/v1/secrets/admin_tok/usage")
        assert usage.status_code == 200, usage.text
        assert any(item["kind"] == "provider" for item in usage.json()["used_by"])
        revoked = http.delete(f"/v1/secrets/admin_tok/bindings/{binding_id}")
        assert revoked.status_code == 200, revoked.text
        after = http.get("/v1/secrets/admin_tok").json()
        assert all(item["target"] != parsed["bindings"][0]["target"] for item in after["bindings"])
