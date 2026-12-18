"""C5: HTTP tool template rendering, schema validation, variables and timeout."""

from __future__ import annotations

import json
import time

import pytest

from capabilities import requires
from fakes.http_tool_server import FakeHttpToolServer
from fakes.server_base import json_response
from tests.helpers import approve_pending_bindings


def _write_group(driver, base_url: str, timeout_seconds: int = 30) -> None:
    target = driver.vault() / "http-tools" / "render.toml"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(
        f'''[group]
name = "render"
default_env = "test"
timeout_seconds = {timeout_seconds}

[env.test]
base_url = "{base_url}"
auth = {{ type = "bearer", secret = "secret://render_tok" }}
variables = {{ mode = "test", prefix = "v1" }}

[[tool]]
name = "create"
method = "POST"
path = "/items/{{id}}?tag={{tag}}&mode={{env:mode}}"
description = "Create an item via rendered template"
body_template = "{{\\"id\\": {{id}}, \\"msg\\": \\"note: {{note}}\\", \\"tags\\": {{tags}}, \\"fixed\\": true}}"
input_schema = {{ type = "object", additionalProperties = false, required = ["id", "tag", "note", "tags"], properties = {{ id = {{ type = "string" }}, tag = {{ type = "array", items = {{ type = "string" }} }}, note = {{ type = "string", maxLength = 40 }}, tags = {{ type = "array", items = {{ type = "string" }} }} }} }}

[tool.headers]
x-cid = "CID={{env:prefix}}"

[[tool]]
name = "slow"
method = "POST"
path = "/fail/timeout?delay_ms=1800"
description = "Slow endpoint used for timeout verification"
input_schema = {{ type = "object", properties = {{}} }}
'''
    )


@requires("core.http_tools", "gateway.dry_run")
def test_http_tool_render_schema_variables_and_timeout(driver) -> None:
    if getattr(driver, "name", None) != "v2":
        pytest.skip("v2 declarative TOML rendering fixture")
    token = "tok-" + "render-secret-value"
    assert (
        driver.cli("secret", "set", "render_tok", "--stdin", "--json", stdin=token).exit_code
        == 0
    )
    with FakeHttpToolServer(expected_token=token) as upstream:
        upstream.add_route(
            "POST",
            "/items/..%2Fadmin%3Fx%3D1",
            lambda request: json_response(
                {"created": True, "item": request.body_json, "auth_ok": True},
                status=201,
            ),
        )
        _write_group(driver, upstream.base_url, timeout_seconds=1)
        args = {
            "id": "../admin?x=1",
            "tag": ["a", "b c"],
            "note": 'say "hi"',
            "tags": ["t1", "t2"],
        }
        dry = driver.cli(
            "tool", "call", "render:create",
            "--args", json.dumps(args), "--dry-run", "--json",
        )
        assert dry.exit_code == 0, dry.stderr
        preview = dry.json()["dry_run_preview"]
        assert preview["url"] == (
            f"{upstream.base_url}/items/..%2Fadmin%3Fx%3D1?tag=a&tag=b%20c&mode=test"
        )
        assert preview["body"] == {
            "id": "../admin?x=1",
            "msg": 'note: say "hi"',
            "tags": ["t1", "t2"],
            "fixed": True,
        }
        assert ["x-cid", "CID=v1"] in preview["headers"]

        pending = driver.cli(
            "tool", "call", "render:create",
            "--args", json.dumps(args), "--json",
        )
        assert pending.exit_code != 0
        assert "approval_required" in pending.stderr + pending.stdout
        assert upstream.request_count == 0
        assert approve_pending_bindings(driver, secret="render_tok")

        # Schema rejection happens before any upstream request.
        bad = driver.cli(
            "tool", "call", "render:create",
            "--args", json.dumps({**args, "extra": True}), "--json",
        )
        assert bad.exit_code != 0
        assert "invalid_tool_args" in bad.stderr + bad.stdout
        assert upstream.request_count == 0

        call = driver.cli(
            "tool", "call", "render:create",
            "--args", json.dumps(args), "--json",
        )
        assert call.exit_code == 0, call.stderr
        assert call.json()["output"]["item"] == {
            "id": "../admin?x=1",
            "msg": 'note: say "hi"',
            "tags": ["t1", "t2"],
            "fixed": True,
        }
        request = upstream.requests[-1]
        assert request.path == "/items/..%2Fadmin%3Fx%3D1"
        assert request.query["tag"] == "b c"
        assert request.query["mode"] == "test"
        assert request.header("x-cid") == "CID=v1"
        assert request.header("authorization") == f"Bearer {token}"
        assert token not in call.stdout + call.stderr

        started = time.monotonic()
        timed_out = driver.cli(
            "tool", "call", "render:slow", "--args", "{}", "--json",
        )
        elapsed = time.monotonic() - started
        assert timed_out.exit_code != 0
        assert "tool_transport_error" in timed_out.stderr + timed_out.stdout
        assert elapsed < 1.6, f"timeout_seconds was not applied (elapsed={elapsed:.2f}s)"
