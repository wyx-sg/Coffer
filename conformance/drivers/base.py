"""Driver protocol, CLI result type, isolation helpers and port allocation."""

from __future__ import annotations

import json
import os
import random
import socket
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Mapping, Protocol


@dataclass
class CliResult:
    exit_code: int
    stdout: str
    stderr: str

    def json(self) -> Any:
        text = self.stdout.strip()
        if not text:
            raise ValueError(
                f"CLI produced empty stdout (exit_code={self.exit_code}, stderr={self.stderr!r})"
            )
        return json.loads(text)


class CofferDriver(Protocol):
    name: str  # "v1" | "v2"

    def start(self, home: Path, env: dict[str, str]) -> None: ...
    def stop(self) -> None: ...
    def cli(
        self,
        *args: str,
        stdin: str | None = None,
        timeout: float = 30,
    ) -> CliResult: ...
    def vault(self) -> Path: ...
    def supports(self, capability: str) -> bool: ...


class IsolationGuard:
    """Hard safety guard: every reported home/data path must stay inside the
    per-test temporary HOME, so a release binary or stray config can never
    touch the real user's Coffer state."""

    def __init__(self, home: Path) -> None:
        self._home = home.resolve()

    def is_within(self, candidate: str | Path) -> bool:
        try:
            resolved = Path(candidate).expanduser().resolve()
        except OSError:
            return False
        return resolved == self._home or resolved.is_relative_to(self._home)

    def assert_within(self, candidate: str | Path, *, what: str) -> Path:
        if not self.is_within(candidate):
            raise RuntimeError(
                f"Refusing to continue: {what} {candidate!r} is outside isolated HOME "
                f"{str(self._home)!r}. Use a debug build (v2) or check the environment."
            )
        return Path(candidate).expanduser().resolve()


_BASE_PATH_KEYS = ("PATH", "USER", "LOGNAME", "LANG", "LC_ALL", "TMPDIR", "SHELL")

# Ambient variables that must never leak into an isolated test process.
_SCRUB_PREFIXES = ("COFFER_",)
_SCRUB_KEYS = {
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
    "SSL_CERT_FILE",
    "REQUESTS_CA_BUNDLE",
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "PYTHONPATH",
    "PYTHONHOME",
    "KEYRING_BACKEND",
}


def build_isolated_env(
    home: Path,
    *,
    fakes_agents_dir: Path | None = None,
    extra: Mapping[str, str] | None = None,
) -> dict[str, str]:
    """Construct a sanitized baseline environment for one isolated HOME."""
    env: dict[str, str] = {}
    for key in _BASE_PATH_KEYS:
        if key in os.environ:
            env[key] = os.environ[key]
    env.setdefault("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
    env.setdefault("USER", "test")
    env.setdefault("LOGNAME", env["USER"])
    env.setdefault("LANG", "en_US.UTF-8")
    env.setdefault("LC_ALL", "en_US.UTF-8")
    env.setdefault("TMPDIR", "/tmp")
    env.setdefault("SHELL", "/bin/zsh")

    for key in list(env):
        if key in _SCRUB_KEYS or any(key.startswith(p) for p in _SCRUB_PREFIXES):
            env.pop(key, None)

    if fakes_agents_dir is not None:
        env["PATH"] = f"{fakes_agents_dir}{os.pathsep}{env['PATH']}"

    env.update(
        {
            "HOME": str(home),
            "NO_PROXY": "127.0.0.1,localhost",
            "no_proxy": "127.0.0.1,localhost",
            "GIT_CONFIG_GLOBAL": "/dev/null",
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_AUTHOR_NAME": "Test",
            "GIT_AUTHOR_EMAIL": "test@example.com",
            "GIT_COMMITTER_NAME": "Test",
            "GIT_COMMITTER_EMAIL": "test@example.com",
            "PYTHON_KEYRING_BACKEND": "keyring.backends.fail.Keyring",
        }
    )
    if extra:
        env.update({k: v for k, v in extra.items() if v is not None})
    return env


def free_port(host: str = "127.0.0.1") -> int:
    """Ask the OS for one currently free loopback port."""
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind((host, 0))
        return int(sock.getsockname()[1])


def find_free_port_range(
    span: int = 20,
    *,
    host: str = "127.0.0.1",
    low: int = 20000,
    high: int = 60000,
    avoid: tuple[int, int] = (38470, 38471),
    attempts: int = 80,
) -> tuple[int, int]:
    """Find a contiguous block of ``span`` bindable ports, avoiding daily ports."""
    rng = random.Random()
    for _ in range(attempts):
        start = rng.randint(low, high - span)
        end = start + span - 1
        if any(start <= port <= end for port in avoid):
            continue
        sockets: list[socket.socket] = []
        try:
            for port in range(start, end + 1):
                sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
                sockets.append(sock)
                sock.bind((host, port))
        except OSError:
            continue
        else:
            return start, end
        finally:
            for sock in sockets:
                sock.close()
    raise RuntimeError(f"unable to find a free contiguous port range of {span} ports")
