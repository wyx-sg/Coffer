"""C2: model provider projection, health probing and daemon-managed proxy."""

from __future__ import annotations

import json
import os
import stat
import time
from pathlib import Path

import httpx
import pytest

from capabilities import requires
from fakes.model_provider import FakeModelProvider
from tests.helpers import approve_pending_bindings


def _wait_proxy_ready(driver, timeout: float = 8.0) -> dict:
    deadline = time.monotonic() + timeout
    last: dict = {}
    while time.monotonic() < deadline:
        res = driver.cli("status", "--json")
        if res.exit_code == 0:
            data = res.json()
            proxy = data.get("proxy") or {}
            last = proxy
            if proxy.get("status") == "running" and proxy.get("bound_addr"):
                return proxy
        time.sleep(0.1)
    raise AssertionError(f"managed proxy did not become ready: {last!r}")


@requires("provider.health")
def test_provider_health_probe_states(driver) -> None:
    good_key = "sk-provider-health-good"
    bad_key = "sk-provider-health-bad"
    with FakeModelProvider(anthropic_key=good_key) as upstream:
        added = driver.cli(
            "provider", "add",
            "--name", "corp", "--kind", "anthropic",
            "--base-url", upstream.base_url,
            "--secret", "corp_key", "--secret-value", good_key,
            "--model", "deepseek-v3", "--json",
        )
        assert added.exit_code == 0, added.stderr
        assert approve_pending_bindings(driver, secret="corp_key")
        good = driver.cli("provider", "health", "corp", "--refresh", "--json")
        assert good.exit_code == 0, good.stderr
        payload = good.json()
        assert payload["status"] == "reachable", payload
        assert payload["source"] == "check"

        # Approval is bound to endpoint origin; editing base_url requires a new approval.
        providers_file = driver.vault() / "providers.toml"
        original_providers = providers_file.read_text()
        providers_file.write_text(original_providers.replace(upstream.base_url, "http://127.0.0.1:9"))
        req_before_move = len(upstream.requests)
        moved = driver.cli("provider", "health", "corp", "--refresh", "--json").json()
        assert moved["status"] == "pending_approval", moved
        assert len(upstream.requests) == req_before_move
        providers_file.write_text(original_providers)

        bad_add = driver.cli(
            "provider", "add",
            "--name", "badcorp", "--kind", "anthropic",
            "--base-url", upstream.base_url,
            "--secret", "bad_key", "--secret-value", bad_key, "--json",
        )
        assert bad_add.exit_code == 0, bad_add.stderr
        assert approve_pending_bindings(driver, secret="bad_key")
        rejected = driver.cli("provider", "health", "badcorp", "--refresh", "--json").json()
        assert rejected["status"] == "key_rejected", rejected
        assert good_key not in json.dumps(rejected)

        upstream.set_health_status(500, provider="anthropic")
        down = driver.cli("provider", "health", "corp", "--refresh", "--json").json()
        assert down["status"] == "unreachable", down

        # Unbound secret provider skips probing and never sends the key.
        driver.cli("secret", "set", "unbound_key", "--stdin", "--json", stdin=good_key)
        vault = driver.vault()
        providers_path = vault / "providers.toml"
        providers_path.write_text(
            providers_path.read_text()
            + '\n[[provider]]\nname = "unbound"\nkind = "anthropic"\n'
            + f'base_url = "{upstream.base_url}"\nsecret = "secret://unbound_key"\n'
        )
        req_before = len(upstream.requests)
        unbound = driver.cli("provider", "health", "unbound", "--refresh", "--json").json()
        assert unbound["status"] == "pending_approval", unbound
        assert len(upstream.requests) == req_before

        listed = driver.cli("provider", "health", "--all", "--json")
        assert listed.exit_code == 0, listed.stderr
        statuses = {item["provider"]: item["status"] for item in listed.json()["health"]}
        assert statuses.get("corp") == "unreachable"
        assert statuses.get("badcorp") == "key_rejected"


@requires("provider.project_claude", "provider.project_codex", "provider.project_opencode")
def test_non_invasive_provider_projection_and_deprojection(driver, isolated_home: Path) -> None:
    upstream_key = "sk-projection-upstream"
    with FakeModelProvider(anthropic_key=upstream_key) as upstream:
        added = driver.cli(
            "provider", "add",
            "--name", "corp", "--kind", "anthropic",
            "--base-url", upstream.base_url,
            "--secret", "corp_key", "--secret-value", upstream_key,
            "--model", "deepseek-v3", "--model", "deepseek-lite", "--json",
        )
        assert added.exit_code == 0, added.stderr
        assert approve_pending_bindings(driver, secret="corp_key")

        claude_dir = isolated_home / ".claude"
        claude_dir.mkdir(parents=True, exist_ok=True)
        claude_settings = claude_dir / "settings.json"
        claude_settings.write_text(json.dumps({"theme": "dark", "env": {"USER_FLAG": "1"}}))
        projected = driver.cli(
            "provider", "project", "--agent", "claude", "--provider", "corp",
            "--model", "deepseek-v3", "--haiku", "claude-haiku-4-5", "--json",
        )
        assert projected.exit_code == 0, projected.stderr
        claude = json.loads(claude_settings.read_text())
        assert claude["theme"] == "dark"
        assert claude["model"] == "deepseek-v3"
        helper = claude["apiKeyHelper"]
        assert "proxy token --agent claude" in helper
        assert "coffer" in helper
        env = claude["env"]
        assert env["FOO" if "FOO" in env else "USER_FLAG"] == "1"
        assert env["ANTHROPIC_BASE_URL"].startswith("http://127.0.0.1:")
        assert env["ANTHROPIC_BASE_URL"].endswith("/corp")
        assert "ANTHROPIC_MODEL" not in env
        assert env["ANTHROPIC_DEFAULT_HAIKU_MODEL"] == "claude-haiku-4-5"
        assert "127.0.0.1,localhost" in env["NO_PROXY"]
        picker_models = claude["modelPicker"]["models"]
        assert all(item["description"] == "via Coffer" for item in picker_models)

        codex_dir = isolated_home / ".codex"
        codex_dir.mkdir(parents=True, exist_ok=True)
        codex_config = codex_dir / "config.toml"
        codex_config.write_text("# keep this comment\napproval_policy = \"on-request\"\n")
        codex_out = driver.cli(
            "provider", "project", "--agent", "codex", "--provider", "corp",
            "--model", "deepseek-v3", "--json",
        )
        assert codex_out.exit_code == 0, codex_out.stderr
        codex_text = codex_config.read_text()
        assert "# keep this comment" in codex_text
        assert 'approval_policy = "on-request"' in codex_text
        assert 'model = "deepseek-v3"' in codex_text
        assert 'model_provider = "coffer"' in codex_text
        assert "[model_providers.coffer]" in codex_text
        assert 'wire_api = "responses"' in codex_text
        assert "supports_websockets = false" in codex_text
        assert "requires_openai_auth = false" in codex_text
        assert "proxy" in codex_text and "token" in codex_text and "--agent" in codex_text
        assert "timeout_ms = 30000" in codex_text
        catalog = codex_dir / "coffer-model-catalog.json"
        assert catalog.exists()
        catalog_json = json.loads(catalog.read_text())
        assert [m["slug"] for m in catalog_json["models"]] == ["deepseek-v3", "deepseek-lite"]
        assert "model_catalog_json" in codex_text

        opencode_dir = isolated_home / ".config" / "opencode"
        opencode_dir.mkdir(parents=True, exist_ok=True)
        jsonc = opencode_dir / "opencode.jsonc"
        jsonc.write_text("// user comment\n{ \"theme\": \"light\" }\n")
        oc_out = driver.cli(
            "provider", "project", "--agent", "opencode", "--provider", "corp",
            "--model", "deepseek-v3", "--json",
        )
        assert oc_out.exit_code == 0, oc_out.stderr
        assert oc_out.json().get("hint")
        assert jsonc.read_text().startswith("// user comment")
        oc_path = opencode_dir / "opencode.json"
        oc = json.loads(oc_path.read_text())
        assert oc["model"] == "coffer/deepseek-v3"
        coffer_provider = oc["provider"]["coffer"]
        assert coffer_provider["npm"] == "@ai-sdk/openai"
        assert coffer_provider["name"] == "Coffer (corp)"
        assert coffer_provider["options"]["baseURL"].endswith("/corp")
        token_file = isolated_home / ".coffer-v2" / "local" / "proxy-tokens" / "opencode"
        assert token_file.exists()
        assert stat.S_IMODE(os.stat(token_file).st_mode) == 0o600
        assert coffer_provider["options"]["apiKey"] == f"{{file:{token_file}}}"
        assert token_file.read_text() == driver.cli("proxy", "token", "--agent", "opencode").stdout.strip()

        # Unsupported hosts fail with an explicit structured error code.
        for agent in ("antigravity", "cursor"):
            unsupported = driver.cli(
                "provider", "project", "--agent", agent, "--provider", "corp", "--model", "deepseek-v3", "--json"
            )
            assert unsupported.exit_code != 0
            assert "provider_projection_unsupported" in unsupported.stderr

        # Reverse projection is lossless and removes managed artifacts.
        for agent in ("claude", "codex", "opencode"):
            de = driver.cli("provider", "deproject", "--agent", agent, "--json")
            assert de.exit_code == 0, de.stderr
        claude_after = json.loads(claude_settings.read_text())
        assert claude_after["theme"] == "dark"
        assert "apiKeyHelper" not in claude_after
        assert "model" not in claude_after
        assert "modelPicker" not in claude_after
        assert "ANTHROPIC_BASE_URL" not in claude_after["env"]
        assert claude_after["env"]["USER_FLAG"] == "1"
        codex_after = codex_config.read_text()
        assert "# keep this comment" in codex_after
        assert "[model_providers.coffer]" not in codex_after
        assert "model_provider" not in codex_after
        assert not catalog.exists()
        oc_after = json.loads(oc_path.read_text())
        assert "coffer" not in oc_after.get("provider", {})
        assert "model" not in oc_after
        assert not token_file.exists()


@requires("provider.managed_proxy")
def test_managed_proxy_streams_with_injected_key_and_hot_swaps(driver) -> None:
    upstream_key = "sk-managed-proxy-key"
    with FakeModelProvider(anthropic_key=upstream_key) as upstream:
        proxy = _wait_proxy_ready(driver)
        bound_addr = proxy["bound_addr"]
        added = driver.cli(
            "provider", "add",
            "--name", "corp", "--kind", "anthropic",
            "--base-url", upstream.base_url,
            "--secret", "corp_key", "--secret-value", upstream_key,
            "--model", "deepseek-v3", "--json",
        )
        assert added.exit_code == 0, added.stderr
        assert approve_pending_bindings(driver, secret="corp_key")
        token = driver.cli("proxy", "token", "--agent", "claude").stdout.strip()
        assert token

        client = httpx.Client(trust_env=False, timeout=10.0)
        # Browser Origin header and non-loopback Host are rejected.
        origin = client.post(
            f"http://{bound_addr}/corp/v1/messages",
            headers={"x-api-key": token, "origin": "https://evil.example"},
            json={"model": "deepseek-v3", "messages": []},
        )
        assert origin.status_code == 403
        bad_token = client.post(
            f"http://{bound_addr}/corp/v1/messages",
            headers={"x-api-key": "wrong"},
            json={"model": "deepseek-v3", "messages": []},
        )
        assert bad_token.status_code == 401

        streamed = client.post(
            f"http://{bound_addr}/corp/v1/messages",
            headers={"x-api-key": token},
            json={"model": "deepseek-v3", "stream": True, "messages": [{"role": "user", "content": "hi"}]},
        )
        assert streamed.status_code == 200, streamed.text
        assert "Hello from fake model." in streamed.text
        upstream.wait_for(lambda r: r.path == "/v1/messages" and r.method == "POST")
        msg_req = [r for r in upstream.requests if r.path == "/v1/messages"][-1]
        assert msg_req.header("x-api-key") == upstream_key
        assert token not in json.dumps(upstream.requests[0].__dict__, default=str) if upstream.requests else True

        # Usage telemetry is recorded by the daemon from the proxy control channel.
        deadline = time.monotonic() + 5.0
        usage_ok = False
        while time.monotonic() < deadline:
            usage = driver.cli("usage", "--json")
            if usage.exit_code == 0 and usage.json().get("requests", 0) >= 1:
                usage_ok = True
                break
            time.sleep(0.1)
        assert usage_ok, driver.cli("usage", "--json").stdout

        # Hot config push: adding a second provider is live without daemon restart.
        openai_key = "sk-openai-hot"
        upstream.openai_key = openai_key
        added2 = driver.cli(
            "provider", "add",
            "--name", "corp2", "--kind", "openai",
            "--base-url", upstream.base_url,
            "--secret", "corp2_key", "--secret-value", openai_key,
            "--model", "gpt-4o", "--json",
        )
        assert added2.exit_code == 0, added2.stderr
        assert approve_pending_bindings(driver, secret="corp2_key")
        time.sleep(0.3)
        chat = client.post(
            f"http://{bound_addr}/corp2/v1/chat/completions",
            headers={"authorization": f"Bearer {token}"},
            json={"model": "gpt-4o", "stream": False, "messages": []},
        )
        assert chat.status_code == 200, chat.text
        assert chat.json()["choices"][0]["message"]["content"] == "Hello from fake model."

        # Proxy usage observation updates provider health without extra probes.
        health = driver.cli("provider", "health", "corp", "--json")
        assert health.exit_code == 0, health.stderr
        assert health.json()["status"] == "reachable"
