"""Smoke: vault directory isolation and local bare-remote push/pull."""

from __future__ import annotations

from pathlib import Path

from capabilities import requires
from tests.helpers import complete_pairing_onboarding, run_git, seed_bare_remote


@requires("core.status")
def test_vault_dir_is_isolated_and_writable(driver, isolated_home: Path) -> None:
    vault = driver.vault()
    assert vault.is_dir()
    assert vault.resolve().is_relative_to(isolated_home.resolve())
    probe = vault / "conformance-write-probe.txt"
    probe.write_text("ok")
    assert probe.read_text() == "ok"
    probe.unlink()


@requires("core.vault_git")
def test_vault_init_push_and_pull_via_bare_remote(
    driver,
    isolated_home: Path,
    home_factory,
    fake_agents,
    driver_factory,
) -> None:
    if getattr(driver, "name", "") == "v2":
        bare = isolated_home / "remote-empty.git"
        run_git(["init", "--bare", str(bare)], cwd=isolated_home)
        set_res = driver.cli("sync", "remote", "set", str(bare), "--json")
        assert set_res.exit_code == 0, set_res.stderr
        first = driver.vault() / "notes" / "one.md"
        first.parent.mkdir(parents=True, exist_ok=True)
        first.write_text("first note\n")
        now_res = driver.cli("sync", "now", "--json")
        assert now_res.exit_code == 0, now_res.stderr
        assert now_res.json()["round"]["status"] == "ok"
        second_home = home_factory()
        with driver_factory.start(second_home, extra_env=fake_agents.env_vars) as second:
            preview = second.cli("sync", "join", str(bare), "--dry-run", "--json")
            assert preview.exit_code == 0, preview.stderr
            joined = second.cli("sync", "join", str(bare), "--json")
            assert joined.exit_code == 0, joined.stderr
            assert (second.vault() / "notes" / "one.md").read_text() == "first note\n"
            complete_pairing_onboarding(driver, second, bare)
            second_note = second.vault() / "notes" / "two.md"
            second_note.write_text("second note\n")
            pushed = second.cli("sync", "now", "--json")
            assert pushed.exit_code == 0, pushed.stderr
            pulled = driver.cli("sync", "now", "--json")
            assert pulled.exit_code == 0, pulled.stderr
            assert (driver.vault() / "notes" / "two.md").read_text() == "second note\n"
        return

    bare, _seed = seed_bare_remote(isolated_home)

    init_res = driver.cli("vault", "init", "--from", str(bare), "--json")
    assert init_res.exit_code == 0, init_res.stderr

    first = driver.vault() / "notes" / "one.md"
    first.parent.mkdir(parents=True, exist_ok=True)
    first.write_text("first note\n")
    push_res = driver.cli("vault", "push", "--json")
    assert push_res.exit_code == 0, push_res.stderr

    second_home = home_factory()
    with driver_factory.start(second_home, extra_env=fake_agents.env_vars) as second:
        clone_res = second.cli("vault", "init", "--from", str(bare), "--json")
        assert clone_res.exit_code == 0, clone_res.stderr
        assert (second.vault() / "notes" / "one.md").read_text() == "first note\n"

        second_note = driver.vault() / "notes" / "two.md"
        second_note.write_text("second note\n")
        push2 = driver.cli("vault", "push", "--json")
        assert push2.exit_code == 0, push2.stderr

        pull_res = second.cli("vault", "pull", "--json")
        assert pull_res.exit_code == 0, pull_res.stderr
        assert (second.vault() / "notes" / "two.md").read_text() == "second note\n"
