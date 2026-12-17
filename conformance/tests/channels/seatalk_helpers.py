"""Helpers to configure a v2 SeaTalk channel wired to the fake Open API + SDK stub."""

from __future__ import annotations

import sys
from pathlib import Path

from fakes.seatalk_sdk_stub import write_sdk_package
from tests.channels.test_pairing_and_gate import wait_until

_REPO_ROOT = Path(__file__).resolve().parents[3]
BRIDGE = _REPO_ROOT / "bridges" / "seatalk-bridge" / "coffer_seatalk_bridge.py"


def add_seatalk_channel(
    driver,
    st,
    isolated_home: Path,
    *,
    name: str = "st",
    secret_value: str | None = None,
    sdk_dir: Path | None = None,
    extra: tuple[str, ...] = (),
    expect_connected: bool = True,
) -> None:
    secret_name = f"secret-{name}"
    value = secret_value if secret_value is not None else st.app_secret
    res = driver.cli("secret", "set", secret_name, "--stdin", "--json", stdin=value)
    assert res.exit_code == 0, res.stderr
    if sdk_dir is None:
        package = write_sdk_package(isolated_home / f"sdk-{name}", control_url=st.base_url)
        sdk_dir = package.parent
    args = [
        "channel", "add", name,
        "--type", "seatalk",
        "--agent", "claude",
        "--app-id", st.app_id,
        "--app-secret-ref", f"secret://{secret_name}",
        "--api-base-url", st.base_url,
        "--sdk-dir", str(sdk_dir),
        "--bridge-command", sys.executable,
        "--bridge-arg", str(BRIDGE),
    ]
    if "--wait-text" not in extra:
        args += ["--wait-text", "0"]
    if "--wait-forward" not in extra:
        args += ["--wait-forward", "0"]
    args += [*extra, "--json"]
    added = driver.cli(*args)
    assert added.exit_code == 0, added.stderr
    if expect_connected:
        wait_until(
            lambda: driver.cli("channel", "status", name, "--json").json()["health_state"]
            == "connected",
            timeout=12,
        )


def pair_seatalk(driver, st, *, employee_code: str = "emp-1", name: str = "st") -> None:
    code = driver.cli("channel", "pair", name, "--json").json()["code"]
    st.inject_dm(employee_code=employee_code, text=f"/start {code}")
    st.wait_for_sent(
        lambda m: m.employee_code == employee_code and "Paired" in m.text, timeout=10
    )
