"""Smoke: status / doctor / isolation boundary / stop-start lifecycle."""

from __future__ import annotations

from pathlib import Path

from capabilities import requires


@requires("core.status")
def test_status_reports_daemon_and_isolated_home(driver, isolated_home: Path) -> None:
    res = driver.cli("status", "--json")
    assert res.exit_code == 0, res.stderr
    data = res.json()
    assert data["daemon_running"] is True
    assert data["version"]
    reported_home = Path(data["home_dir"]).resolve()
    assert reported_home.is_relative_to(isolated_home.resolve()), (
        f"home_dir {reported_home} escaped isolated HOME {isolated_home.resolve()}"
    )


@requires("core.doctor")
def test_doctor_reports_daemon_reachable(driver) -> None:
    res = driver.cli("doctor", "--json")
    assert res.exit_code == 0, res.stderr
    data = res.json()
    assert data["daemon_reachable"] is True
    assert Path(data["home_dir"]).resolve().is_relative_to(
        Path(driver.vault()).resolve().parent
    )


@requires("core.status")
def test_stop_then_start_same_home(driver, isolated_home: Path, driver_env) -> None:
    driver.stop()
    driver.start(isolated_home, driver_env)
    res = driver.cli("status", "--json")
    assert res.exit_code == 0, res.stderr
    data = res.json()
    assert data["daemon_running"] is True
    assert Path(data["home_dir"]).resolve().is_relative_to(isolated_home.resolve())
