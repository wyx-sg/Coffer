"""V2Driver: manages the Rust ``coffer`` debug binary over a UDS daemon.

State lives under the isolated HOME's ``.coffer-v2`` directory. A preflight
``coffer doctor --json`` hard-checks that the binary resolves its home inside
that isolated directory before we ever spawn the daemon (release builds ignore
``$HOME`` and must be refused).
"""

from __future__ import annotations

import json
import os
import signal
import subprocess
import time
from pathlib import Path

from .base import CliResult, IsolationGuard, free_port

_V2_CAPABILITIES: frozenset[str] = frozenset(
    {
        "approval.external_r3",
        "skill.import_local_archive_git",
        "skill.adopt",
        "skill.requires_check",
        "skill.history_rollback",
        "skill.drift",
        "kb.lint",
        "kb.search",
        "kb.group_privacy",
        "agents.five_hosts",
        "agents.global_instructions",
        "agents.unsync",
        "channels.pairing",
        "channels.owner_gate",
        "channels.persistent_conversation",
        "channels.auto_resume",
        "channels.commands",
        "channels.parallel_threads",
        "channels.group_mention",
        "channels.coalescing",
        "channels.held_queue",
        "channels.cards_buttons",
        "channels.notify_tool",
        "channels.read_thread_tool",
        "channels.people_places",
        "channels.reply_rewrite_chunk",
        "channels.media_voice",
        "channels.quote_forward",
        "channels.health",
        "channels.seatalk",
        "channels.telegram",
        "core.status",
        "core.doctor",
        "core.vault_git",
        "core.secrets_crud",
        "core.http_tools",
        "core.skills_list",
        "gateway.dry_run",
        "gateway.risk_policy",
        "ops.log_cli",
        "ops.migrate_v1",
        "sync.mvp",
        "ops.system_notify",
        "ops.uninstall",
        "ops.launch_agent",
        "ops.sqlite_migrations",
        "ops.experiments",
        "ops.usage_by_task",
        "ops.trace_correlation",
        "provider.project_claude",
        "provider.project_codex",
        "provider.project_opencode",
        "provider.health",
        "provider.managed_proxy",
        "gateway.mcp_stdio",
        "gateway.mcp_http",
        "gateway.unified_search_call",
        "gateway.dry_run",
        "gateway.risk_policy",
        "secret.run_masking",
        "secret.master_key_backup",
    }
)


class V2Driver:
    name = "v2"

    def __init__(self, v2_bin: Path, *, daemon_timeout: float = 10.0) -> None:
        self._v2_bin = Path(v2_bin)
        self._timeout = daemon_timeout
        self._home: Path | None = None
        self._env: dict[str, str] = {}
        self._proc: subprocess.Popen[bytes] | None = None
        self._log_path: Path | None = None
        self._log_fh: object | None = None
        self._guard: IsolationGuard | None = None

    # -- capabilities ---------------------------------------------------------

    def supports(self, capability: str) -> bool:
        return capability in _V2_CAPABILITIES

    # -- lifecycle ------------------------------------------------------------

    def start(self, home: Path, env: dict[str, str]) -> None:
        if not (self._v2_bin.is_file() and os.access(self._v2_bin, os.X_OK)):
            raise RuntimeError(
                f"v2 binary not found or not executable: {self._v2_bin}. "
                "Build it first with `cargo build --bin coffer`."
            )
        self._home = Path(home)
        self._guard = IsolationGuard(self._home)
        self._env = dict(env)
        self._env["COFFER_BIN"] = str(self._v2_bin)

        doctor = subprocess.run(
            [str(self._v2_bin), "doctor", "--json"],
            cwd=self._home,
            env=self._env,
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
            check=False,
        )
        if doctor.returncode != 0:
            raise RuntimeError(
                f"v2 preflight `coffer doctor --json` failed (exit {doctor.returncode}): "
                f"{doctor.stderr.strip()}"
            )
        try:
            doctor_json = json.loads(doctor.stdout)
        except json.JSONDecodeError as exc:
            raise RuntimeError(f"v2 preflight doctor returned invalid JSON: {exc}") from exc
        reported_home = doctor_json.get("home_dir")
        if not reported_home:
            raise RuntimeError("v2 preflight doctor did not report home_dir")
        self._guard.assert_within(reported_home, what="v2 doctor home_dir")

        # Managed proxy port isolation: c2 honors COFFER_PROXY_PORT in test/debug.
        self._env["COFFER_PROXY_PORT"] = str(free_port())

        self._log_path = self._home / ".coffer-v2-daemon.log"
        self._log_fh = open(self._log_path, "wb")
        try:
            self._proc = subprocess.Popen(
                [str(self._v2_bin), "daemon"],
                cwd=self._home,
                env=self._env,
                stdin=subprocess.DEVNULL,
                stdout=self._log_fh,
                stderr=subprocess.STDOUT,
                start_new_session=True,
            )
            self._wait_ready()
        except Exception:
            self.stop()
            raise

    def _wait_ready(self) -> None:
        assert self._home is not None and self._proc is not None
        sock = self._home / ".coffer-v2" / "run" / "daemon.sock"
        deadline = time.monotonic() + self._timeout
        last_detail = "daemon socket not observed yet"
        while time.monotonic() < deadline:
            if self._proc.poll() is not None:
                raise RuntimeError(
                    f"v2 daemon exited before becoming ready (code {self._proc.returncode}).\n"
                    f"{self.daemon_log_tail(80)}"
                )
            if sock.exists():
                try:
                    res = self.cli("status", "--json", timeout=3)
                except Exception as exc:  # noqa: BLE001 - diagnostic retry
                    last_detail = f"status probe raised {exc!r}"
                else:
                    if res.exit_code == 0:
                        try:
                            data = res.json()
                        except ValueError as exc:
                            last_detail = f"status JSON decode failed: {exc}"
                        else:
                            if data.get("daemon_running") is True:
                                reported = str(data.get("home_dir", ""))
                                if self._guard and self._guard.is_within(reported):
                                    return
                                raise RuntimeError(
                                    "Refusing to use v2 daemon: status home_dir "
                                    f"{reported!r} is outside isolated HOME"
                                )
                            last_detail = f"daemon_running not true: {data!r}"
                    else:
                        last_detail = (
                            f"status exit={res.exit_code} stderr={res.stderr.strip()[:200]}"
                        )
            time.sleep(0.05)
        raise RuntimeError(
            f"v2 daemon did not become ready within {self._timeout:.1f}s "
            f"({last_detail}).\n{self.daemon_log_tail(80)}"
        )

    def stop(self) -> None:
        proc = self._proc
        if proc is not None:
            self._terminate_process_group(proc)
            self._proc = None
        self._reap_orphans()
        if self._log_fh is not None:
            try:
                self._log_fh.close()  # type: ignore[attr-defined]
            except OSError:
                pass
            self._log_fh = None

    @staticmethod
    def _signal_group(proc: subprocess.Popen[bytes], sig: int) -> bool:
        try:
            os.killpg(os.getpgid(proc.pid), sig)
            return True
        except (ProcessLookupError, PermissionError):
            return False

    def _terminate_process_group(self, proc: subprocess.Popen[bytes]) -> None:
        if proc.poll() is None:
            self._signal_group(proc, signal.SIGINT)
            try:
                proc.wait(timeout=5.0)
                return
            except subprocess.TimeoutExpired:
                pass
        if proc.poll() is None:
            self._signal_group(proc, signal.SIGTERM)
            try:
                proc.wait(timeout=2.0)
                return
            except subprocess.TimeoutExpired:
                pass
        if proc.poll() is None:
            self._signal_group(proc, signal.SIGKILL)
            try:
                proc.wait(timeout=2.0)
            except subprocess.TimeoutExpired:
                pass

    def _reap_orphans(self) -> None:
        """Best-effort cleanup of a managed proxy written into our isolated home."""
        if self._home is None:
            return
        proxy_json = self._home / ".coffer-v2" / "local" / "proxy.json"
        if not proxy_json.exists():
            return
        try:
            data = json.loads(proxy_json.read_text())
            pid = int(data.get("pid", 0))
        except (OSError, ValueError, TypeError):
            return
        if pid <= 0 or pid == os.getpid():
            return
        if not self._pid_belongs_to_home(pid):
            return
        for sig in (signal.SIGTERM, signal.SIGKILL):
            try:
                os.kill(pid, sig)
            except (ProcessLookupError, PermissionError):
                return
            deadline = time.monotonic() + 1.0
            while time.monotonic() < deadline:
                try:
                    os.kill(pid, 0)
                except ProcessLookupError:
                    return
                except PermissionError:
                    return
                time.sleep(0.05)

    def _pid_belongs_to_home(self, pid: int) -> bool:
        assert self._home is not None
        try:
            out = subprocess.run(
                ["ps", "eww", "-p", str(pid), "-o", "command="],
                capture_output=True,
                text=True,
                timeout=3,
                check=False,
            )
        except (OSError, subprocess.TimeoutExpired):
            return False
        text = out.stdout
        return f"HOME={self._home}" in text or str(self._home) in text

    # -- CLI / paths / diagnostics -------------------------------------------

    def cli(
        self,
        *args: str,
        stdin: str | None = None,
        timeout: float = 30,
    ) -> CliResult:
        cmd = [str(self._v2_bin), *args]
        run_kwargs: dict[str, object] = {
            "cwd": self._home,
            "env": self._env,
            "capture_output": True,
            "text": True,
            "timeout": timeout,
            "check": False,
        }
        if stdin is not None:
            run_kwargs["input"] = stdin
        else:
            run_kwargs["stdin"] = subprocess.DEVNULL
        try:
            proc = subprocess.run(cmd, **run_kwargs)  # type: ignore[arg-type]
        except subprocess.TimeoutExpired as exc:
            out = exc.stdout if isinstance(exc.stdout, str) else ""
            err = exc.stderr if isinstance(exc.stderr, str) else ""
            return CliResult(124, out, f"{err}\ncli timeout after {timeout}s".strip())
        return CliResult(proc.returncode, proc.stdout or "", proc.stderr or "")

    def vault(self) -> Path:
        if self._home is None:
            raise RuntimeError("driver not started")
        return self._home / ".coffer-v2" / "vault"

    def daemon_log_tail(self, lines: int = 100) -> str:
        if self._log_path is None or not self._log_path.exists():
            return "(no daemon log)"
        try:
            text = self._log_path.read_text(errors="replace")
        except OSError as exc:
            return f"(failed to read daemon log: {exc})"
        tail = text.splitlines()[-lines:]
        return "\n".join(tail) if tail else "(empty daemon log)"
