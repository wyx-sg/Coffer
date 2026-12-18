"""Multi-machine sync: join with a different vault key, .cfk import unlocks secrets."""

from __future__ import annotations

from pathlib import Path

from capabilities import requires
from tests.helpers import run_git


def _bare(isolated_home: Path) -> Path:
    bare = isolated_home / "remote.git"
    run_git(["init", "--bare", str(bare)], cwd=isolated_home)
    return bare


@requires("sync.mvp", "secret.master_key_backup")
def test_sync_join_key_differs_then_cfk_import_unlocks_secrets(
    driver, isolated_home: Path, home_factory, driver_factory, fake_agents
) -> None:
    bare = _bare(isolated_home)
    assert driver.cli("sync", "remote", "set", str(bare), "--json").exit_code == 0
    readme = driver.vault() / "knowledge" / "team" / "README.md"
    readme.parent.mkdir(parents=True, exist_ok=True)
    readme.write_text("# Team\n")
    secret_value = "join-key-secret-value-123456"
    set_secret = driver.cli(
        "secret", "set", "join_secret", "--stdin", "--json", stdin=secret_value
    )
    assert set_secret.exit_code == 0, set_secret.stderr
    fp1 = driver.cli("secret", "key", "fingerprint", "--json").json()["fingerprint"]
    cfk = isolated_home / "join-key.cfk"
    exported = driver.cli(
        "--json",
        "secret",
        "key",
        "export",
        "--out",
        str(cfk),
        "--passphrase-stdin",
        stdin="correct-horse-battery",
    )
    assert exported.exit_code == 0, exported.stderr
    assert driver.cli("sync", "now", "--json").exit_code == 0

    second_home = home_factory()
    second_cm = driver_factory.start(second_home, extra_env=fake_agents.env_vars)
    second = second_cm.__enter__()
    try:
        fp2 = second.cli("secret", "key", "fingerprint", "--json").json()["fingerprint"]
        assert fp2 != fp1
        preview = second.cli("sync", "join", str(bare), "--dry-run", "--json")
        assert preview.exit_code == 0, preview.stderr
        assert preview.json()["key_state"] == "differs"
        joined = second.cli("sync", "join", str(bare), "--json")
        assert joined.exit_code == 0, joined.stderr
        joined_json = joined.json()
        assert joined_json["status"]["key_state"] == "differs"
        assert (second.vault() / "knowledge" / "team" / "README.md").exists()
        enc = second.vault() / "secrets" / "join_secret.enc"
        assert enc.exists()
        before = enc.read_bytes()

        status = second.cli("sync", "status", "--json").json()
        assert status["key_state"] == "differs"
        assert any(item["kind"] == "key_differs" for item in status["needs_you"])
        # A round while the key differs must not rewrite or delete remote ciphertext.
        now = second.cli("sync", "now", "--json")
        assert now.exit_code == 0, now.stderr
        assert enc.read_bytes() == before
        assert (
            second.cli("secret", "key", "fingerprint", "--json").json()["fingerprint"]
            == fp2
        )

        imported = second.cli(
            "--json",
            "secret",
            "key",
            "import",
            str(cfk),
            "--passphrase-stdin",
            stdin="correct-horse-battery",
        )
        assert imported.exit_code == 0, imported.stderr
        imported_json = imported.json()
        assert imported_json["fingerprint"] == fp1
        assert imported_json["replaced"] is True
        assert imported_json["readable_count"] >= 1
        assert imported_json["locked_refs"] == []

        after = second.cli("sync", "status", "--json").json()
        assert after["key_state"] == "same"
        assert not any(item["kind"] == "key_differs" for item in after["needs_you"])
        assert "secret://join_secret" in second.cli("secret", "list", "--json").json()["secrets"]
        followup = second.cli("sync", "now", "--json")
        assert followup.exit_code == 0, followup.stderr
        assert followup.json()["round"]["status"] == "ok"
    finally:
        second_cm.__exit__(None, None, None)
