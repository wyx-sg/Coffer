"""Shared helpers for conformance smoke tests (v1/v2 neutral)."""

from __future__ import annotations

import json
import os
import subprocess
from pathlib import Path
from typing import Any


def _toml_str(value: str) -> str:
    return '"' + value.replace("\\", "\\\\").replace('"', '\\"') + '"'


def _v2_toml(
    name: str,
    *,
    default_env: str,
    base_url: str,
    bearer_secret: str,
    tools: list[dict[str, Any]],
) -> str:
    lines = [
        "[group]",
        f"name = {_toml_str(name)}",
        f"default_env = {_toml_str(default_env)}",
        "",
        f"[env.{default_env}]",
        f"base_url = {_toml_str(base_url)}",
        f'auth = {{ type = "bearer", secret = {_toml_str("secret://" + bearer_secret)} }}',
        "",
    ]
    for tool in tools:
        method = str(tool["method"]).upper()
        lines.extend(
            [
                "[[tool]]",
                f"name = {_toml_str(str(tool['name']))}",
                f"method = {_toml_str(method)}",
                f"path = {_toml_str(str(tool['path']))}",
                f"description = {_toml_str(str(tool.get('description', '')))}",
                "input_schema = { type = \"object\" }",
                "",
            ]
        )
    return "\n".join(lines)


def register_http_tool_group(
    driver: Any,
    name: str,
    *,
    base_url: str,
    bearer_secret: str,
    tools: list[dict[str, Any]],
    default_env: str = "test",
) -> None:
    """Register a custom HTTP tool group pointing at a fake upstream.

    v2 reads declarative TOML from ``vault/http-tools/<name>.toml``; v1 is driven
    through its ``custom-tool group create`` + ``custom-tool tool add`` CLI.
    """
    if getattr(driver, "name", None) == "v2":
        target = driver.vault() / "http-tools" / f"{name}.toml"
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(
            _v2_toml(
                name,
                default_env=default_env,
                base_url=base_url,
                bearer_secret=bearer_secret,
                tools=tools,
            )
        )
        return
    secret_name = driver.secret_name_for_label(bearer_secret)
    created = driver.invoke(
        [
            "custom-tool",
            "group",
            "create",
            name,
            "--env",
            f"{default_env}={base_url}",
            "--secret-header",
            f"Authorization={secret_name}:Bearer",
            "--json",
        ]
    )
    if created.exit_code != 0:
        raise AssertionError(
            f"v1 custom-tool group create failed: exit={created.exit_code} "
            f"stderr={created.stderr!r} stdout={created.stdout!r}"
        )
    for tool in tools:
        method = str(tool["method"]).upper()
        read_only = bool(tool.get("read_only", method in ("GET", "HEAD")))
        path_params = [
            part.split("}", 1)[0]
            for part in str(tool["path"]).split("{")[1:]
            if "}" in part and part.split("}", 1)[0]
        ]
        schema = {
            "type": "object",
            "properties": {param: {"type": "string"} for param in path_params},
            "required": path_params,
        }
        argv = [
            "custom-tool",
            "tool",
            "add",
            name,
            "--name",
            str(tool["name"]),
            "--method",
            method,
            "--path",
            str(tool["path"]),
            "--description",
            str(tool.get("description", "")),
            "--schema",
            json.dumps(schema),
        ]
        argv.append("--read-only" if read_only else "--changes-data")
        argv.append("--json")
        added = driver.invoke(argv)
        if added.exit_code != 0:
            raise AssertionError(
                f"v1 custom-tool tool add failed: exit={added.exit_code} "
                f"stderr={added.stderr!r} stdout={added.stdout!r}"
            )


def approve_pending_bindings(
    driver: Any,
    *,
    secret: str | None = None,
    target_prefix: str | None = None,
) -> list[str]:
    """Approve pending SecretDestinationBinding rows over the v2 UDS control plane."""
    if getattr(driver, "name", None) != "v2":
        return []
    import httpx

    sock = driver.vault().parent / "run" / "daemon.sock"
    transport = httpx.HTTPTransport(uds=str(sock))
    approved: list[str] = []
    with httpx.Client(transport=transport, base_url="http://localhost", timeout=10.0) as http:
        listed = http.get("/v1/approvals")
        listed.raise_for_status()
        for item in listed.json().get("pending", []):
            if item.get("kind") != "secret_destination_binding":
                continue
            if secret is not None and item.get("env") != secret:
                continue
            if target_prefix is not None and not str(item.get("tool", "")).startswith(target_prefix):
                continue
            resolved = http.post(
                f"/v1/approvals/{item['id']}/resolve",
                json={"approved": True, "resolved_by": "conformance"},
            )
            if resolved.status_code != 200:
                raise AssertionError(
                    f"approve binding {item!r} failed: {resolved.status_code} {resolved.text}"
                )
            approved.append(str(item["id"]))
    return approved


def run_git(args: list[str], cwd: Path, *, extra_env: dict[str, str] | None = None) -> str:
    env = {
        "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
        "HOME": str(cwd),
        "GIT_CONFIG_GLOBAL": "/dev/null",
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_AUTHOR_NAME": "Test",
        "GIT_AUTHOR_EMAIL": "test@example.com",
        "GIT_COMMITTER_NAME": "Test",
        "GIT_COMMITTER_EMAIL": "test@example.com",
        "LANG": "en_US.UTF-8",
        "LC_ALL": "en_US.UTF-8",
    }
    if extra_env:
        env.update(extra_env)
    proc = subprocess.run(
        ["git", *args],
        cwd=cwd,
        env=env,
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        raise AssertionError(
            f"git {' '.join(args)} failed ({proc.returncode}): {proc.stderr.strip()}"
        )
    return proc.stdout.strip()


def seed_bare_remote(workspace: Path) -> tuple[Path, Path]:
    """Create a local bare remote seeded with one commit on ``main``."""
    bare = workspace / "remote.git"
    seed = workspace / "seed"
    seed.mkdir(parents=True, exist_ok=True)
    run_git(["init", "--bare", str(bare)], cwd=workspace)
    run_git(["init", "-b", "main"], cwd=seed)
    (seed / "README.md").write_text("# demo vault\n")
    run_git(["add", "README.md"], cwd=seed)
    run_git(["commit", "-m", "chore: seed vault"], cwd=seed)
    run_git(["remote", "add", "origin", str(bare)], cwd=seed)
    run_git(["push", "-u", "origin", "HEAD"], cwd=seed)
    return bare, seed
