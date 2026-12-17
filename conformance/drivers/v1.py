"""V1Driver: runs the Python (``main`` branch) Coffer daemon from its worktree.

The driver points at ``<v1_root>/backend/.venv`` (created with ``uv sync``),
allocates a dynamic free port range so it never collides with a daily daemon on
38470/38471, forces the fail-keyring backend, and translates v2-style CLI calls
through :class:`V1CliTranslator`.
"""

from __future__ import annotations

import json
import os
import signal
import subprocess
import time
from pathlib import Path
from typing import Any

import httpx

from .base import CliResult, IsolationGuard, find_free_port_range
from .v1_cli import V1CliTranslator

_CORE_CAPABILITIES: frozenset[str] = frozenset(
    {
        "core.status",
        "core.doctor",
        "core.secrets_crud",
        "core.http_tools",
        "core.skills_list",
        "gateway.dry_run",
        "gateway.risk_policy",
        "ops.log_cli",
    }
)

_CHANNEL_CAPABILITIES: frozenset[str] = frozenset(
    {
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
    }
)

_READY_STATES = {"ready", "ok", "running", "healthy"}
_NOT_READY_STATES = {"booting", "migrating", "starting", "initializing", "setup"}


class V1Driver:
    name = "v1"

    def __init__(self, v1_root: Path | str | None, *, daemon_timeout: float = 20.0) -> None:
        self._v1_root = Path(v1_root).expanduser().resolve() if v1_root else None
        self._timeout = daemon_timeout
        self._home: Path | None = None
        self._env: dict[str, str] = {}
        self._proc: subprocess.Popen[bytes] | None = None
        self._log_path: Path | None = None
        self._log_fh: Any = None
        self._guard: IsolationGuard | None = None
        self._seam_cache: bool | None = None
        # label -> v1 ref ("secret/<hex>") for secrets stored through the driver.
        self.secret_refs: dict[str, str] = {}
        self._translator = V1CliTranslator(self)

    # -- properties used by the translator -----------------------------------

    @property
    def home(self) -> Path:
        if self._home is None:
            raise RuntimeError("driver not started")
        return self._home

    @property
    def backend_dir(self) -> Path:
        if self._v1_root is None:
            raise RuntimeError("--v1-root / COFFER_V1_ROOT is not configured")
        return self._v1_root / "backend"

    @property
    def venv_coffer(self) -> Path:
        return self.backend_dir / ".venv" / "bin" / "coffer"

    @property
    def venv_python(self) -> Path:
        return self.backend_dir / ".venv" / "bin" / "python"

    # -- capabilities ---------------------------------------------------------

    def supports(self, capability: str) -> bool:
        if capability in _CORE_CAPABILITIES:
            return True
        if capability in _CHANNEL_CAPABILITIES:
            return self._channel_seam_available()
        return False

    def _channel_seam_available(self) -> bool:
        """v1 channels need the local api_base_url env seam (coordinated with c1).

        Probe the v1 source tree rather than guessing; without the seam the
        channel black-box tests are reported as unsupported instead of hanging
        against the public network.
        """
        if self._seam_cache is not None:
            return self._seam_cache
        if self._v1_root is None:
            self._seam_cache = False
            return False
        source_root = self.backend_dir / "coffer"
        if not source_root.is_dir():
            self._seam_cache = False
            return False
        seen_telegram = False
        seen_seatalk = False
        for path in source_root.rglob("*.py"):
            try:
                text = path.read_text(errors="ignore")
            except OSError:
                continue
            if "COFFER_TELEGRAM_API_BASE" in text:
                seen_telegram = True
            if "COFFER_SEATALK_API_BASE" in text:
                seen_seatalk = True
            if seen_telegram and seen_seatalk:
                break
        self._seam_cache = seen_telegram and seen_seatalk
        return self._seam_cache

    # -- lifecycle ------------------------------------------------------------

    def start(self, home: Path, env: dict[str, str]) -> None:
        if self._v1_root is None:
            raise RuntimeError(
                "--v1-root (or COFFER_V1_ROOT) is required for --impl v1: point it at a "
                "main-branch worktree containing backend/ with a synced .venv"
            )
        backend = self.backend_dir
        if not (backend / "coffer").is_dir():
            raise RuntimeError(f"not a v1 worktree (missing backend/coffer): {self._v1_root}")
        if not self.venv_coffer.is_file() or not self.venv_python.is_file():
            raise RuntimeError(
                f"v1 virtualenv missing under {backend / '.venv'}; run `uv sync` in {backend}"
            )

        self._home = Path(home)
        self._guard = IsolationGuard(self._home)
        env_home = env.get("HOME")
        if not env_home or Path(env_home).expanduser().resolve() != self._home.resolve():
            raise RuntimeError(
                f"Refusing to start v1 without HOME pointing at isolated HOME {self._home}"
            )
        self._env = dict(env)
        self._env["PYTHON_KEYRING_BACKEND"] = "keyring.backends.fail.Keyring"
        self._env["COFFER_BIN"] = str(self.venv_coffer)

        if "COFFER_PORT_RANGE_START" not in self._env or "COFFER_PORT_RANGE_END" not in self._env:
            start, end = find_free_port_range(20)
            self._env["COFFER_PORT_RANGE_START"] = str(start)
            self._env["COFFER_PORT_RANGE_END"] = str(end)

        self._log_path = self._home / ".coffer-v1-daemon.log"
        self._log_fh = open(self._log_path, "wb")
        try:
            self._proc = subprocess.Popen(
                [str(self.venv_python), "-m", "coffer.infrastructure.daemon.entry"],
                cwd=backend,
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
        if self._home is None or self._proc is None:
            raise RuntimeError("v1 driver not started")
        daemon_json = self._home / ".coffer" / "daemon.json"
        deadline = time.monotonic() + self._timeout
        last_detail = "daemon.json not observed yet"
        with httpx.Client(trust_env=False, timeout=2.0) as client:
            while time.monotonic() < deadline:
                if self._proc.poll() is not None:
                    raise RuntimeError(
                        f"v1 daemon exited before becoming ready (code {self._proc.returncode}).\n"
                        f"{self.daemon_log_tail(80)}"
                    )
                if daemon_json.exists():
                    try:
                        info = json.loads(daemon_json.read_text())
                        port = int(info["port"])
                    except (OSError, ValueError, KeyError, TypeError) as exc:
                        last_detail = f"daemon.json not readable yet: {exc}"
                    else:
                        if self._guard and not self._guard.is_within(daemon_json):
                            raise RuntimeError("daemon.json escaped isolated HOME")
                        try:
                            resp = client.get(f"http://127.0.0.1:{port}/api/v1/daemon/status")
                        except httpx.HTTPError as exc:
                            last_detail = f"status probe error: {type(exc).__name__}"
                        else:
                            if resp.status_code == 200:
                                try:
                                    body: Any = resp.json()
                                except ValueError:
                                    body = {}
                                status = str(body.get("status", "")) if isinstance(body, dict) else ""
                                if status not in _NOT_READY_STATES and (
                                    status in _READY_STATES or not status
                                ):
                                    return
                                last_detail = f"daemon status={status!r}"
                            else:
                                last_detail = f"daemon status HTTP {resp.status_code}"
                time.sleep(0.05)
        raise RuntimeError(
            f"v1 daemon did not become ready within {self._timeout:.1f}s ({last_detail}).\n"
            f"{self.daemon_log_tail(80)}"
        )

    def stop(self) -> None:
        proc = self._proc
        if proc is not None:
            if proc.poll() is None:
                self._signal_group(proc, signal.SIGTERM)
                try:
                    proc.wait(timeout=5.0)
                except subprocess.TimeoutExpired:
                    self._signal_group(proc, signal.SIGKILL)
                    try:
                        proc.wait(timeout=2.0)
                    except subprocess.TimeoutExpired:
                        pass
            self._proc = None
        self._reap_orphans()
        if self._log_fh is not None:
            try:
                self._log_fh.close()
            except OSError:
                pass
            self._log_fh = None

    @staticmethod
    def _signal_group(proc: subprocess.Popen[bytes], sig: int) -> None:
        try:
            os.killpg(os.getpgid(proc.pid), sig)
        except (ProcessLookupError, PermissionError):
            pass

    def _reap_orphans(self) -> None:
        if self._home is None:
            return
        coffer_dir = self._home / ".coffer"
        pids: set[int] = set()
        proxy_file = coffer_dir / "proxy.json"
        if proxy_file.exists():
            try:
                data = json.loads(proxy_file.read_text())
                if isinstance(data, dict) and isinstance(data.get("pid"), int):
                    pids.add(int(data["pid"]))
            except (OSError, ValueError):
                pass
        pid_dir = coffer_dir / "upstream-pids"
        if pid_dir.is_dir():
            try:
                for entry in pid_dir.iterdir():
                    if entry.suffix != ".json":
                        continue
                    try:
                        data = json.loads(entry.read_text())
                        if isinstance(data, dict) and isinstance(data.get("pid"), int):
                            pids.add(int(data["pid"]))
                    except (OSError, ValueError):
                        continue
            except OSError:
                pass
        for pid in pids:
            if pid <= 0 or pid == os.getpid():
                continue
            if not self._pid_belongs_to_home(pid):
                continue
            for sig in (signal.SIGTERM, signal.SIGKILL):
                try:
                    os.kill(pid, sig)
                except (ProcessLookupError, PermissionError):
                    break
                deadline = time.monotonic() + 1.0
                while time.monotonic() < deadline:
                    try:
                        os.kill(pid, 0)
                    except (ProcessLookupError, PermissionError):
                        break
                    time.sleep(0.05)
                else:
                    continue
                break

    def _pid_belongs_to_home(self, pid: int) -> bool:
        if self._home is None:
            return False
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

    # -- invocation / CLI -----------------------------------------------------

    def invoke(
        self, argv: list[str], *, stdin: str | None = None, timeout: float = 30
    ) -> CliResult:
        kwargs: dict[str, Any] = {
            "cwd": self.backend_dir,
            "env": self._env,
            "capture_output": True,
            "text": True,
            "timeout": timeout,
            "check": False,
        }
        if stdin is not None:
            kwargs["input"] = stdin
        else:
            kwargs["stdin"] = subprocess.DEVNULL
        try:
            proc = subprocess.run([str(self.venv_coffer), *argv], **kwargs)
        except subprocess.TimeoutExpired as exc:
            out = exc.stdout if isinstance(exc.stdout, str) else ""
            err = exc.stderr if isinstance(exc.stderr, str) else ""
            return CliResult(124, out, f"{err}\ncli timeout after {timeout}s".strip())
        return CliResult(proc.returncode, proc.stdout or "", proc.stderr or "")

    def cli(
        self,
        *args: str,
        stdin: str | None = None,
        timeout: float = 30,
    ) -> CliResult:
        return self._translator.dispatch(list(args), stdin=stdin, timeout=timeout)

    def vault(self) -> Path:
        if self._home is None:
            raise RuntimeError("driver not started")
        return self._home / ".coffer" / "vault"

    def daemon_log_tail(self, lines: int = 100) -> str:
        if self._log_path is None or not self._log_path.exists():
            return "(no daemon log)"
        try:
            text = self._log_path.read_text(errors="replace")
        except OSError as exc:
            return f"(failed to read daemon log: {exc})"
        tail = text.splitlines()[-lines:]
        return "\n".join(tail) if tail else "(empty daemon log)"

    # -- helpers for test helpers --------------------------------------------

    def secret_name_for_label(self, label: str) -> str:
        """v1 custom-tool headers cite a standalone secret by its store name
        (the ``<hex>`` part of ``secret/<hex>``), not its label."""
        ref = self.secret_refs.get(label)
        if not ref:
            self._translator._present_secret_refs()
            ref = self.secret_refs.get(label)
        if not ref:
            raise KeyError(f"no v1 secret stored for label {label!r}")
        return ref.split("/", 1)[1] if ref.startswith("secret/") else ref
