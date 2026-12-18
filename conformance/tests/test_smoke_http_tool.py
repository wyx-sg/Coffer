"""Smoke: HTTP tool dry-run, authenticated call, and no replay on failure."""

from __future__ import annotations

import json
import secrets

from capabilities import requires
from fakes.http_tool_server import FakeHttpToolServer
from tests.helpers import approve_pending_bindings, register_http_tool_group


@requires("core.http_tools", "gateway.dry_run")
def test_http_tool_dry_run_call_and_no_replay(driver) -> None:
    token = "tok-" + secrets.token_urlsafe(18)
    set_res = driver.cli("secret", "set", "api_tok", "--stdin", "--json", stdin=token)
    assert set_res.exit_code == 0, set_res.stderr

    with FakeHttpToolServer(expected_token=token) as upstream:
        register_http_tool_group(
            driver,
            "billing",
            base_url=upstream.base_url,
            bearer_secret="api_tok",
            tools=[
                {
                    "name": "get_item",
                    "method": "GET",
                    "path": "/items/{id}",
                    "description": "Fetch one item",
                    "read_only": True,
                },
                {
                    "name": "create_item",
                    "method": "POST",
                    "path": "/items",
                    "description": "Create an item",
                    "read_only": False,
                },
                {
                    "name": "fail_write",
                    "method": "POST",
                    "path": "/fail/500",
                    "description": "Always fails with 500",
                    "read_only": False,
                },
            ],
        )

        listed = driver.cli("tools", "list", "--json")
        assert listed.exit_code == 0, listed.stderr
        names = {tool["name"] for tool in listed.json()["tools"]}
        assert {
            "billing:get_item",
            "billing:create_item",
            "billing:fail_write",
        } <= names

        dry = driver.cli(
            "tool",
            "call",
            "billing:get_item",
            "--args",
            json.dumps({"id": "42"}),
            "--dry-run",
            "--json",
        )
        assert dry.exit_code == 0, dry.stderr
        dry_json = dry.json()
        assert dry_json["request_state"] == "not_sent"
        preview = dry_json["dry_run_preview"]
        assert preview["url"] == f"{upstream.base_url}/items/42"
        assert token not in dry.stdout + dry.stderr
        assert upstream.request_count == 0

        pending = driver.cli(
            "tool",
            "call",
            "billing:get_item",
            "--args",
            json.dumps({"id": "42"}),
            "--json",
        )
        assert pending.exit_code != 0
        assert "approval_required" in pending.stderr + pending.stdout
        # Unapproved binding must fail closed before any request reaches upstream.
        assert upstream.request_count == 0
        assert approve_pending_bindings(driver, secret="api_tok")
        call = driver.cli(
            "tool",
            "call",
            "billing:get_item",
            "--args",
            json.dumps({"id": "42"}),
            "--json",
        )
        assert call.exit_code == 0, call.stderr
        call_json = call.json()
        assert call_json["ok"] is True
        assert call_json["status_code"] == 200
        assert call_json["request_state"] == "completed"
        assert token not in call.stdout + call.stderr
        assert upstream.request_count == 1
        assert upstream.requests[-1].headers.get("authorization") == f"Bearer {token}"
        output = call_json["output"]
        assert output["auth_ok"] is True
        assert output["id"] == "42"

        failed = driver.cli("tool", "call", "billing:fail_write", "--args", "{}", "--json")
        assert failed.exit_code == 0, failed.stderr
        failed_json = failed.json()
        assert failed_json["ok"] is False
        assert failed_json["status_code"] == 500
        # A failed write is never replayed automatically: exactly one request.
        assert upstream.count("POST", "/fail/500") == 1
