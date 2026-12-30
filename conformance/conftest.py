"""Pytest wiring for the Axrel conformance suite: CLI options, isolated HOME,
driver fixtures, capability gating, failure log attachment and progress table."""

from __future__ import annotations

import json
import os
import secrets
import shutil
import sys
import tempfile
import time
from collections import defaultdict
from contextlib import contextmanager
from pathlib import Path
from types import SimpleNamespace
from typing import Any, Callable, Iterator

import pytest

_CONFORMANCE_DIR = Path(__file__).resolve().parent
if str(_CONFORMANCE_DIR) not in sys.path:
    sys.path.insert(0, str(_CONFORMANCE_DIR))

from capabilities import ALL_CAPABILITIES  # noqa: E402
from drivers.base import CliResult, build_isolated_env  # noqa: E402
from drivers.v1 import V1Driver  # noqa: E402
from drivers.v2 import V2Driver  # noqa: E402

AGENTS_DIR = _CONFORMANCE_DIR / "fakes" / "agents"
_REPO_ROOT = _CONFORMANCE_DIR.parent
_DEFAULT_V2_BIN = _REPO_ROOT / "target" / "debug" / "axrel"

_UNSET = object()
_DOMAINS: dict[str, set[str]] = {}
_STATS: dict[str, dict[str, int]] = defaultdict(
    lambda: {"passed": 0, "skipped": 0, "failed": 0}
)
_COUNTED: set[str] = set()


def _env_bool(name: str) -> bool:
    return os.environ.get(name, "").strip().lower() in {"1", "true", "yes", "on"}


def pytest_addoption(parser: pytest.Parser) -> None:
    group = parser.getgroup("axrel-conformance")
    env_impl = os.environ.get("AXREL_IMPL", "v2").strip().lower()
    if env_impl not in {"v1", "v2"}:
        env_impl = "v2"
    group.addoption(
        "--impl",
        action="store",
        choices=("v1", "v2"),
        default=env_impl,
        help="Target implementation: v1 or v2 (default: AXREL_IMPL or v2)",
    )
    group.addoption(
        "--v1-root",
        action="store",
        default=os.environ.get("AXREL_V1_ROOT") or None,
        help="main-branch worktree root containing backend/ (default: AXREL_V1_ROOT)",
    )
    group.addoption(
        "--v2-bin",
        action="store",
        default=os.environ.get("AXREL_V2_BIN") or str(_DEFAULT_V2_BIN),
        help="v2 axrel binary path (default: AXREL_V2_BIN or target/debug/axrel)",
    )
    group.addoption(
        "--keep-tmp",
        action="store_true",
        default=_env_bool("AXREL_KEEP_TMP"),
        help="Keep temporary HOME dirs and print their paths",
    )
    group.addoption(
        "--strict-capabilities",
        action="store_true",
        default=_env_bool("AXREL_STRICT_CAPABILITIES"),
        help="Fail instead of skipping tests that need unsupported capabilities",
    )
    env_timeout = os.environ.get("AXREL_DAEMON_TIMEOUT")
    group.addoption(
        "--daemon-timeout",
        action="store",
        type=float,
        default=float(env_timeout) if env_timeout else None,
        help="Daemon start/health timeout seconds (default: v2 10 / v1 20)",
    )


# -- option helpers -----------------------------------------------------------


def _impl(config: pytest.Config) -> str:
    return str(config.getoption("impl"))


def _v1_root(config: pytest.Config) -> Path | None:
    raw = config.getoption("v1_root") or os.environ.get("AXREL_V1_ROOT")
    return Path(str(raw)).expanduser() if raw else None


def _v2_bin(config: pytest.Config) -> Path:
    raw = config.getoption("v2_bin") or os.environ.get("AXREL_V2_BIN") or str(_DEFAULT_V2_BIN)
    return Path(str(raw)).expanduser()


def _daemon_timeout(config: pytest.Config) -> float | None:
    value = config.getoption("daemon_timeout")
    return float(value) if value is not None else None


def _probe(config: pytest.Config) -> V1Driver | V2Driver:
    cached = getattr(config, "_axrel_probe", _UNSET)
    if cached is not _UNSET:
        return cached  # type: ignore[no-any-return]
    timeout = _daemon_timeout(config)
    driver: V1Driver | V2Driver
    if _impl(config) == "v1":
        driver = V1Driver(_v1_root(config), daemon_timeout=timeout or 20.0)
    else:
        driver = V2Driver(_v2_bin(config), daemon_timeout=timeout or 10.0)
    setattr(config, "_axrel_probe", driver)
    return driver


# -- capability gating + summary hooks ---------------------------------------


def pytest_collection_modifyitems(
    session: pytest.Session, config: pytest.Config, items: list[pytest.Item]
) -> None:
    del session
    _DOMAINS.clear()
    _STATS.clear()
    _COUNTED.clear()
    for item in items:
        marker = item.get_closest_marker("requires")
        if marker is None:
            continue
        caps = [str(cap) for cap in marker.args]
        unknown = [cap for cap in caps if cap not in ALL_CAPABILITIES]
        if unknown:
            raise pytest.UsageError(
                f"Unknown conformance capability name(s) {unknown} on {item.nodeid}"
            )
        _DOMAINS[item.nodeid] = {cap.split(".", 1)[0] for cap in caps}


def pytest_runtest_setup(item: pytest.Item) -> None:
    marker = item.get_closest_marker("requires")
    if marker is None:
        return
    caps = [str(cap) for cap in marker.args]
    try:
        probe = _probe(item.config)
    except Exception as exc:  # noqa: BLE001 - report as a capability gap
        if item.config.getoption("strict_capabilities"):
            pytest.fail(f"capability probe failed under strict mode: {exc}")
        pytest.skip(f"capability probe unavailable: {exc}")
        return
    missing = [cap for cap in caps if not probe.supports(cap)]
    if missing:
        if item.config.getoption("strict_capabilities"):
            pytest.fail(
                f"missing required capability under strict mode: {', '.join(missing)}"
            )
        pytest.skip(
            f"impl={_impl(item.config)} does not declare capability: {', '.join(missing)}"
        )


def pytest_runtest_logreport(report: pytest.TestReport) -> None:
    if report.when == "setup":
        if report.skipped:
            outcome = "skipped"
        elif report.failed:
            outcome = "failed"
        else:
            return
    elif report.when == "call":
        outcome = report.outcome
    else:
        return
    domains = _DOMAINS.get(report.nodeid)
    if not domains or report.nodeid in _COUNTED:
        return
    _COUNTED.add(report.nodeid)
    for domain in domains:
        if outcome in ("passed", "failed", "skipped"):
            _STATS[domain][outcome] += 1


def pytest_terminal_summary(
    terminalreporter: Any, exitstatus: int, config: pytest.Config
) -> None:
    del exitstatus
    kept: list[Path] = getattr(config, "_axrel_kept", [])
    if kept:
        terminalreporter.write_sep("=", "kept temporary HOME directories (--keep-tmp)")
        for path in kept:
            terminalreporter.write_line(str(path))
    if not _STATS:
        return
    terminalreporter.write_sep(
        "=", f"Axrel conformance capability progress (impl={_impl(config)})"
    )
    terminalreporter.write_line(f"{'domain':<12} {'passed':>7} {'skipped':>8} {'failed':>7}")
    for domain in sorted(_STATS):
        row = _STATS[domain]
        terminalreporter.write_line(
            f"{domain:<12} {row['passed']:>7} {row['skipped']:>8} {row['failed']:>7}"
        )


@pytest.hookimpl(hookwrapper=True)
def pytest_runtest_makereport(item: pytest.Item, call: pytest.CallInfo[Any]) -> Iterator[None]:
    outcome = yield
    report = outcome.get_result()
    if report.when != "call" or not report.failed:
        return
    driver = getattr(item, "_axrel_driver", None)
    if driver is None:
        return
    try:
        tail = driver.daemon_log_tail(100)
    except Exception as exc:  # noqa: BLE001 - best-effort diagnostics
        tail = f"(failed to read daemon log: {exc})"
    report.sections.append((f"{driver.name} daemon log tail", tail))


# -- fixtures -----------------------------------------------------------------


@pytest.fixture
def home_factory(request: pytest.FixtureRequest) -> Iterator[Callable[[], Path]]:
    config = request.config
    keep_tmp = bool(config.getoption("keep_tmp"))
    created: list[Path] = []
    kept: list[Path] = getattr(config, "_axrel_kept", [])
    if not hasattr(config, "_axrel_kept"):
        setattr(config, "_axrel_kept", kept)

    def make() -> Path:
        path = Path(tempfile.mkdtemp(prefix=f"cf-{secrets.token_hex(4)}", dir="/tmp"))
        created.append(path)
        return path

    yield make
    for path in created:
        if keep_tmp:
            kept.append(path)
        else:
            shutil.rmtree(path, ignore_errors=True)


@pytest.fixture
def isolated_home(home_factory: Callable[[], Path]) -> Path:
    return home_factory()


class FakeAgentsController:
    """Controls the fake `claude` / `codex` executables for one test."""

    def __init__(self, home: Path) -> None:
        self.home = home
        self.log_path = home / "fake-agent.jsonl"
        self.script_path = home / "fake-agent-script.json"
        self.script_path.write_text(
            json.dumps(
                {
                    "rules": [],
                    "default": {"reply": "Echo: {prompt}", "session_id_prefix": "fake-sess"},
                }
            )
        )

    @property
    def env_vars(self) -> dict[str, str]:
        return {
            "FAKE_AGENT_LOG": str(self.log_path),
            "FAKE_AGENT_SCRIPT": str(self.script_path),
        }

    def set_script(self, script: dict[str, Any]) -> None:
        self.script_path.write_text(json.dumps(script))

    def read_log(self) -> list[dict[str, Any]]:
        if not self.log_path.exists():
            return []
        events: list[dict[str, Any]] = []
        for line in self.log_path.read_text(errors="replace").splitlines():
            line = line.strip()
            if not line:
                continue
            try:
                parsed = json.loads(line)
            except json.JSONDecodeError:
                continue
            if isinstance(parsed, dict):
                events.append(parsed)
        return events

    def wait_for_call(
        self,
        predicate: Callable[[dict[str, Any]], bool],
        timeout: float = 5.0,
    ) -> dict[str, Any]:
        deadline = time.monotonic() + timeout
        while True:
            for event in self.read_log():
                if predicate(event):
                    return event
            if time.monotonic() >= deadline:
                raise TimeoutError(
                    f"fake agent call not observed within {timeout}s; "
                    f"log={self.read_log()!r}"
                )
            time.sleep(0.05)


@pytest.fixture
def fake_agents(isolated_home: Path) -> FakeAgentsController:
    return FakeAgentsController(isolated_home)


@pytest.fixture
def driver_factory(
    request: pytest.FixtureRequest,
) -> Callable[..., Any]:
    config = request.config

    @contextmanager
    def start(
        home: Path,
        *,
        extra_env: dict[str, str] | None = None,
    ) -> Iterator[V1Driver | V2Driver]:
        impl = _impl(config)
        timeout = _daemon_timeout(config)
        env = build_isolated_env(home, fakes_agents_dir=AGENTS_DIR, extra=extra_env)
        driver: V1Driver | V2Driver
        if impl == "v2":
            driver = V2Driver(_v2_bin(config), daemon_timeout=timeout or 10.0)
        else:
            root = _v1_root(config)
            if root is None:
                raise pytest.UsageError(
                    "--v1-root (or AXREL_V1_ROOT) is required for --impl v1"
                )
            driver = V1Driver(root, daemon_timeout=timeout or 20.0)
        driver.start(home, env)
        try:
            yield driver
        finally:
            driver.stop()

    return SimpleNamespace(start=start)


@pytest.fixture
def driver_env(isolated_home: Path, fake_agents: FakeAgentsController) -> dict[str, str]:
    return build_isolated_env(
        isolated_home, fakes_agents_dir=AGENTS_DIR, extra=fake_agents.env_vars
    )


@pytest.fixture
def driver(
    request: pytest.FixtureRequest,
    isolated_home: Path,
    driver_factory: Callable[..., Any],
    fake_agents: FakeAgentsController,
) -> Iterator[V1Driver | V2Driver]:
    with driver_factory.start(isolated_home, extra_env=fake_agents.env_vars) as active:
        setattr(request.node, "_axrel_driver", active)
        yield active


# Re-exported for tests that want the CLI result type without importing drivers.
__all__ = ["CliResult", "FakeAgentsController", "driver", "driver_factory", "fake_agents", "isolated_home"]
