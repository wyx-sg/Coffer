"""v2→v1 CLI translation and output normalization for V1Driver.

The conformance suite speaks the v2 CLI contract. V1Driver translates each
call into the equivalent v1 (Python, ``main`` branch) command and normalizes the
JSON output into the v2 wire shape.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import TYPE_CHECKING, Any

from .base import CliResult

if TYPE_CHECKING:
    from .v1 import V1Driver

_AGENT_ID_MAP = {
    "claude_code": "claude",
    "claude-code": "claude",
    "codex": "codex",
    "antigravity": "antigravity",
    "cursor": "cursor",
    "opencode": "opencode",
}
_READY_STATES = {"ready", "ok", "running", "healthy"}
_NOT_READY_STATES = {"booting", "migrating", "starting", "initializing", "setup"}


def _dumps(payload: Any) -> str:
    return json.dumps(payload, ensure_ascii=False)


def _envelope(
    code: str,
    message: str,
    *,
    next_action: str = "",
    request_state: str = "not_sent",
) -> str:
    return _dumps(
        {
            "error_code": code,
            "message": message,
            "request_state": request_state,
            "next_action": next_action,
        }
    )


def _opt_value(args: list[str], flag: str) -> str | None:
    if flag in args:
        idx = args.index(flag)
        if idx + 1 < len(args):
            return args[idx + 1]
    return None


def _first_positional(args: list[str], value_flags: tuple[str, ...] = ()) -> str | None:
    skip = False
    for item in args:
        if skip:
            skip = False
            continue
        if item in value_flags:
            skip = True
            continue
        if not item.startswith("-"):
            return item
    return None


class V1CliTranslator:
    def __init__(self, owner: V1Driver) -> None:
        self.owner = owner

    # -- dispatch -------------------------------------------------------------

    def dispatch(
        self, args: list[str], *, stdin: str | None = None, timeout: float = 30
    ) -> CliResult:
        if not args:
            return CliResult(1, "", _envelope("cli_invalid_args", "missing command"))
        cmd, rest = args[0], args[1:]
        if cmd == "status":
            return self._status()
        if cmd == "doctor":
            return self._doctor()
        if cmd == "secret":
            return self._secret(rest, stdin, timeout)
        if cmd == "tools":
            if rest[:1] == ["list"]:
                return self._tools_list()
            if rest[:1] == ["env"]:
                return self._tools_env(rest[1:])
        if cmd == "tool" and rest[:1] == ["call"]:
            return self._tool_call(rest[1:], stdin, timeout)
        if cmd == "skill" and rest[:1] == ["list"]:
            return self._skill_list()
        if cmd == "agents" and rest[:1] == ["sync"]:
            return self._agents_sync()
        if cmd == "log":
            return self._log(rest)
        return CliResult(
            1,
            "",
            _envelope(
                "unsupported_v2_cli_translation",
                f"v1 driver does not translate `coffer {' '.join(args[:2])}` yet",
            ),
        )

    # -- status / doctor ------------------------------------------------------

    def _daemon_status_payload(self) -> tuple[int, dict[str, Any] | None, CliResult]:
        res = self.owner.invoke(["daemon", "status", "--json"])
        data: dict[str, Any] | None = None
        if res.exit_code == 0:
            try:
                parsed = res.json()
                if isinstance(parsed, dict):
                    data = parsed
            except ValueError:
                data = None
        return res.exit_code, data, res

    def _version(self) -> str:
        _, data, _ = self._daemon_status_payload()
        if data and isinstance(data.get("version"), str):
            return str(data["version"])
        res = self.owner.invoke(["--version"])
        return res.stdout.strip() if res.exit_code == 0 else ""

    def _status(self) -> CliResult:
        exit_code, data, _ = self._daemon_status_payload()
        status = str((data or {}).get("status", ""))
        daemon_running = exit_code == 0 and status in _READY_STATES
        snapshot = {
            "version": (data or {}).get("version") or self._version(),
            "home_dir": str(self.owner.home / ".coffer"),
            "security_tier": "file",
            "daemon_running": daemon_running,
            "secret_count": len(self._present_secret_refs()),
        }
        return CliResult(0, _dumps(snapshot), "")

    def _doctor(self) -> CliResult:
        exit_code, data, _ = self._daemon_status_payload()
        status = str((data or {}).get("status", ""))
        reachable = exit_code == 0 and status in _READY_STATES and status not in _NOT_READY_STATES
        payload = {
            "version": (data or {}).get("version") or self._version(),
            "home_dir": str(self.owner.home / ".coffer"),
            "security_tier": "file",
            "daemon_reachable": bool(reachable),
            "vault_git_initialized": (self.owner.home / ".coffer" / "vault" / ".git").exists(),
        }
        return CliResult(0, _dumps(payload), "")

    # -- secrets --------------------------------------------------------------

    def _present_secret_refs(self) -> list[dict[str, Any]]:
        res = self.owner.invoke(["secret", "list", "--json"])
        if res.exit_code != 0:
            return []
        try:
            data = res.json()
        except ValueError:
            return []
        refs = data.get("refs") if isinstance(data, dict) else None
        if not isinstance(refs, list):
            return []
        out: list[dict[str, Any]] = []
        for entry in refs:
            if not isinstance(entry, dict) or not entry.get("present"):
                continue
            out.append(entry)
            label = entry.get("label")
            ref = entry.get("ref")
            if isinstance(label, str) and label and isinstance(ref, str) and ref:
                self.owner.secret_refs[label] = ref
        return out

    def _secret(self, args: list[str], stdin: str | None, timeout: float) -> CliResult:
        if not args:
            return CliResult(1, "", _envelope("cli_invalid_args", "missing secret subcommand"))
        sub, rest = args[0], args[1:]
        if sub == "set":
            name = _first_positional(rest, ("--value",))
            if not name:
                return CliResult(1, "", _envelope("cli_invalid_args", "secret set needs a name"))
            value = _opt_value(rest, "--value")
            existing = self.owner.secret_refs.get(name)
            if existing:
                argv = ["secret", "set", existing, "--json"]
            else:
                argv = ["secret", "set", "--name", name, "--json"]
            if value is not None:
                argv += ["--value", value]
            res = self.owner.invoke(argv, stdin=stdin if value is None else None, timeout=timeout)
            if res.exit_code != 0:
                return res
            try:
                data = res.json()
            except ValueError:
                data = {}
            ref = str(data.get("ref") or "")
            if not ref:
                uri = str(data.get("uri") or "")
                if uri.startswith("coffer://"):
                    ref = "secret/" + uri.removeprefix("coffer://secret/")
            if ref:
                self.owner.secret_refs[name] = ref
            normalized = {"uri": f"secret://{name}", "ok": True, "v1_ref": ref}
            return CliResult(0, _dumps(normalized), "")
        if sub == "list":
            present = self._present_secret_refs()
            names: list[str] = []
            for entry in present:
                label = entry.get("label")
                ref = entry.get("ref")
                display = label if isinstance(label, str) and label else str(ref or "")
                names.append(f"secret://{display}")
            return CliResult(0, _dumps({"secrets": names}), "")
        if sub == "rm":
            name = _first_positional(rest)
            if not name:
                return CliResult(1, "", _envelope("cli_invalid_args", "secret rm needs a name"))
            ref = self.owner.secret_refs.get(name)
            if not ref:
                self._present_secret_refs()
                ref = self.owner.secret_refs.get(name)
            if not ref:
                return CliResult(
                    1,
                    "",
                    _envelope(
                        "secret_not_found",
                        f"secret not found: secret://{name}",
                        next_action="Run `coffer secret list --json` to inspect existing secret references",
                    ),
                )
            res = self.owner.invoke(["secret", "delete", ref, "--json"], timeout=timeout)
            if res.exit_code != 0:
                return res
            self.owner.secret_refs.pop(name, None)
            return CliResult(0, _dumps({"uri": f"secret://{name}", "ok": True}), "")
        return CliResult(1, "", _envelope("unsupported_v2_cli_translation", f"secret {sub}"))

    # -- tool gateway ---------------------------------------------------------

    def _tools_list(self) -> CliResult:
        res = self.owner.invoke(["custom-tool", "group", "list", "--json"])
        if res.exit_code != 0:
            return self._passthrough_error(res)
        try:
            groups = res.json().get("groups") or []
        except ValueError:
            return self._passthrough_error(res)
        tools: list[dict[str, Any]] = []
        for grp in groups:
            if not isinstance(grp, dict) or not grp.get("name"):
                continue
            name = str(grp["name"])
            show_res = self.owner.invoke(["custom-tool", "group", "show", name, "--json"])
            if show_res.exit_code != 0:
                continue
            try:
                show = show_res.json()
            except ValueError:
                continue
            envs = [
                e.get("name")
                for e in (show.get("environments") or [])
                if isinstance(e, dict) and e.get("name")
            ]
            active = next(
                (envs[i] for i, e in enumerate(show.get("environments") or []) if e.get("enabled", True)),
                envs[0] if envs else "default",
            )
            for tool in show.get("tools") or []:
                if not isinstance(tool, dict) or not tool.get("name"):
                    continue
                tools.append(
                    {
                        "name": f"{name}:{tool['name']}",
                        "group": name,
                        "active_env": active,
                        "available_envs": envs,
                        "risk": "write" if tool.get("changes_data") else "read",
                        "description": tool.get("description") or "",
                    }
                )
        return CliResult(0, _dumps({"tools": tools}), "")

    def _tools_env(self, args: list[str]) -> CliResult:
        if len(args) < 2:
            return CliResult(1, "", _envelope("cli_invalid_args", "tools env needs group and env"))
        group, env = args[0], args[1]
        show_res = self.owner.invoke(["custom-tool", "group", "show", group, "--json"])
        if show_res.exit_code != 0:
            return self._passthrough_error(show_res)
        try:
            show = show_res.json()
        except ValueError:
            return self._passthrough_error(show_res)
        names = [e.get("name") for e in (show.get("environments") or []) if isinstance(e, dict)]
        if env not in names:
            return CliResult(
                1, "", _envelope("unknown_env", f"group {group!r} has no environment {env!r}")
            )
        return CliResult(0, _dumps({"group": group, "active_env": env}), "")

    def _tool_call(
        self, rest: list[str], stdin: str | None, timeout: float
    ) -> CliResult:
        name = _first_positional(rest, ("--args", "--env"))
        if not name:
            return CliResult(1, "", _envelope("cli_invalid_args", "tool call needs a tool name"))
        group, sep, tool = name.partition(":")
        if not sep or not group or not tool:
            return CliResult(1, "", _envelope("invalid_tool_name", f"invalid tool name: {name}"))
        override_env = _opt_value(rest, "--env")
        dry_run = "--dry-run" in rest
        if "--stdin" in rest:
            args_json = (stdin or "").strip() or "{}"
        else:
            args_json = _opt_value(rest, "--args") or "{}"
        argv = [
            "custom-tool",
            "tool",
            "test",
            group,
            tool,
            "--args",
            args_json,
            "--json",
        ]
        if override_env:
            argv += ["--env", override_env]
        if dry_run:
            argv.append("--dry-run")
        res = self.owner.invoke(argv, timeout=timeout)
        return self._normalize_tool_call(res, name, group, tool, override_env, dry_run)

    def _normalize_tool_call(
        self,
        res: CliResult,
        name: str,
        group: str,
        tool: str,
        override_env: str | None,
        dry_run: bool,
    ) -> CliResult:
        data: Any = None
        if res.stdout.strip():
            try:
                data = json.loads(res.stdout)
            except json.JSONDecodeError:
                data = None
        if dry_run:
            if res.exit_code != 0 or not isinstance(data, dict):
                return self._passthrough_error(res)
            headers: list[list[str]] = []
            for header in data.get("headers") or []:
                if isinstance(header, dict):
                    headers.append([str(header.get("name", "")), str(header.get("value", ""))])
            env_name = data.get("environment") or override_env or "default"
            normalized = {
                "ok": True,
                "name": name,
                "env": env_name,
                "risk": "read",
                "request_state": "not_sent",
                "status_code": None,
                "output": None,
                "dry_run_preview": {
                    "method": data.get("method", ""),
                    "url": data.get("url", ""),
                    "headers": headers,
                    "body": data.get("body"),
                },
            }
            return CliResult(0, _dumps(normalized), "")
        if res.exit_code in (0, 7) and isinstance(data, dict):
            status = data.get("status")
            if isinstance(status, int):
                body_text = data.get("body")
                output: Any = None
                if isinstance(body_text, str) and body_text:
                    try:
                        output = json.loads(body_text)
                    except json.JSONDecodeError:
                        output = {"text": body_text}
                elif body_text is not None:
                    output = body_text
                normalized = {
                    "ok": bool(data.get("ok")),
                    "name": name,
                    "env": data.get("environment") or override_env or "default",
                    "risk": "read",
                    "request_state": "completed",
                    "status_code": int(status),
                    "output": output,
                }
                return CliResult(0, _dumps(normalized), "")
            failure = str(data.get("failure") or "unknown")
            message = str(data.get("error") or failure)
            state = "not_sent" if failure.startswith("connect") else "sent_unknown"
            envelope = {
                "error_code": "tool_transport_error",
                "message": message,
                "request_state": state,
                "next_action": "Do NOT auto-retry; verify upstream state before retrying",
            }
            return CliResult(1, "", _dumps(envelope))
        if res.exit_code == 7:
            return self._passthrough_error(res)
        return self._passthrough_error(res)

    # -- skills / agents ------------------------------------------------------

    def _skill_list(self) -> CliResult:
        res = self.owner.invoke(["skill", "list", "--json"])
        if res.exit_code != 0:
            return self._passthrough_error(res)
        names: set[str] = set()
        try:
            for item in res.json().get("items") or []:
                if isinstance(item, dict) and item.get("name"):
                    names.add(str(item["name"]))
        except ValueError:
            return self._passthrough_error(res)
        orphan_res = self.owner.invoke(["skill", "orphan", "list", "--json"])
        if orphan_res.exit_code == 0:
            try:
                for item in orphan_res.json().get("items") or []:
                    if (
                        isinstance(item, dict)
                        and item.get("name")
                        and item.get("valid", True)
                    ):
                        names.add(str(item["name"]))
            except ValueError:
                pass
        return CliResult(0, _dumps({"skills": sorted(names)}), "")

    def _agents_sync(self) -> CliResult:
        orphan_res = self.owner.invoke(["skill", "orphan", "list", "--json"])
        if orphan_res.exit_code == 0:
            try:
                orphans = orphan_res.json().get("items") or []
            except ValueError:
                orphans = []
            for item in orphans:
                if isinstance(item, dict) and item.get("name") and item.get("valid", True):
                    self.owner.invoke(["skill", "orphan", "adopt", str(item["name"]), "--json"])

        listed = self.owner.invoke(["agent", "list", "--json"])
        registered: dict[str, dict[str, Any]] = {}
        if listed.exit_code == 0:
            try:
                for item in listed.json().get("items") or []:
                    if isinstance(item, dict) and item.get("type"):
                        registered[str(item["type"])] = item
            except ValueError:
                pass

        types_res = self.owner.invoke(["agent", "types", "--json"])
        type_entries: list[dict[str, Any]] = []
        if types_res.exit_code == 0:
            try:
                type_entries = [
                    e for e in types_res.json().get("types") or [] if isinstance(e, dict)
                ]
            except ValueError:
                type_entries = []

        for entry in type_entries:
            type_val = str(entry.get("type") or "")
            config_dir = entry.get("config_dir")
            if not type_val or not config_dir or not Path(str(config_dir)).exists():
                continue
            if type_val not in registered:
                add_res = self.owner.invoke(
                    ["agent", "add", "--data", json.dumps({"type": type_val}), "--json"]
                )
                if add_res.exit_code == 0:
                    try:
                        added = add_res.json()
                        if isinstance(added, dict):
                            registered[type_val] = added
                    except ValueError:
                        pass
        if registered and type_entries:
            # Refresh entries whose config dir was registered after listing.
            for agent in registered.values():
                type_val = str(agent.get("type") or "")
                entry = next((e for e in type_entries if e.get("type") == type_val), {})
                if agent.get("config_dir"):
                    continue
                if entry.get("config_dir"):
                    agent["config_dir"] = entry["config_dir"]

        statuses: list[dict[str, Any]] = []
        for type_val, agent in registered.items():
            config_dir = agent.get("config_dir")
            if not config_dir or not Path(str(config_dir)).exists():
                continue
            uid = agent.get("uid")
            if uid:
                self.owner.invoke(["agent", "connect", str(uid), "--json"])
            skills_dir = Path(str(config_dir)) / "skills"
            synced = 0
            if skills_dir.is_dir():
                synced = len(
                    [
                        p
                        for p in skills_dir.iterdir()
                        if not p.name.startswith(".") and p.name != ".DS_Store"
                    ]
                )
            display = str(
                agent.get("display_name")
                or _AGENT_ID_MAP.get(type_val, type_val.replace("_", "-"))
            )
            statuses.append(
                {
                    "id": _AGENT_ID_MAP.get(type_val, type_val.replace("_", "-")),
                    "display_name": display,
                    "skills_dir": str(skills_dir),
                    "installed": True,
                    "synced_skills": synced,
                }
            )
        return CliResult(
            0,
            _dumps({"agents": statuses, "knowledge_docs": 0, "guide_updated": True}),
            "",
        )

    # -- log ------------------------------------------------------------------

    def _log(self, rest: list[str]) -> CliResult:
        limit = _opt_value(rest, "--limit") or "30"
        res = self.owner.invoke(["log", "audit", "--limit", str(limit), "--json"])
        if res.exit_code != 0:
            return self._passthrough_error(res)
        try:
            raw_entries = res.json().get("entries") or []
        except ValueError:
            return self._passthrough_error(res)
        entries: list[dict[str, Any]] = []
        for raw in raw_entries:
            if not isinstance(raw, dict):
                continue
            details = raw.get("details")
            entries.append(
                {
                    "id": int(raw.get("id") or 0),
                    "ts": _iso_epoch(raw.get("timestamp")),
                    "actor": str(raw.get("actor") or ""),
                    "action": str(raw.get("event_type") or raw.get("action") or ""),
                    "target": str(raw.get("resource_name") or raw.get("resource_kind") or ""),
                    "outcome": "ok",
                    "detail": _dumps(details) if details is not None else "",
                }
            )
        return CliResult(0, _dumps({"entries": entries}), "")

    # -- normalization --------------------------------------------------------

    def _passthrough_error(self, res: CliResult) -> CliResult:
        """Translate a v1 error envelope (stderr) into the v2 shape."""
        stderr = res.stderr.strip()
        if not stderr:
            return res
        try:
            parsed = json.loads(stderr)
        except json.JSONDecodeError:
            return res
        if isinstance(parsed, dict) and isinstance(parsed.get("error"), dict):
            inner = parsed["error"]
            code = str(inner.get("code") or "v1_error").lower()
            message = str(inner.get("message") or "")
            envelope = _envelope(code, message)
            return CliResult(res.exit_code, res.stdout, envelope)
        return res


def _iso_epoch(value: Any) -> int:
    if not isinstance(value, str) or not value:
        return 0
    from datetime import datetime

    try:
        parsed = datetime.fromisoformat(value.replace("Z", "+00:00"))
    except ValueError:
        return 0
    return int(parsed.timestamp())
