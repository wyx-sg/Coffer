"""Sync P2/P3: signed commits, pairing SAS + HPKE keyshare, key rotation."""

from __future__ import annotations

import re
from pathlib import Path

import httpx

from capabilities import requires
from tests.helpers import run_git


def _write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


def _bare(isolated_home: Path) -> Path:
    bare = isolated_home / "remote.git"
    run_git(["init", "--bare", str(bare)], cwd=isolated_home)
    return bare


def _uds(driver):
    sock = driver.vault().parent / "run" / "daemon.sock"
    return httpx.Client(
        transport=httpx.HTTPTransport(uds=str(sock)),
        base_url="http://localhost",
        timeout=20.0,
    )


@requires("sync.mvp")
def test_sync_signed_commits_and_unverified_stop(
    driver, isolated_home: Path
) -> None:
    bare = _bare(isolated_home)
    assert driver.cli("sync", "remote", "set", str(bare), "--json").exit_code == 0
    _write(driver.vault() / "knowledge" / "team" / "README.md", "# Team\n")
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr
    descriptor_dir = driver.vault() / ".axrel" / "machines"
    descriptors = list(descriptor_dir.glob("*.toml"))
    assert descriptors
    descriptor_text = descriptors[0].read_text()
    assert "device_pubkey = \"ssh-ed25519 " in descriptor_text
    assert "pairing_pubkey = \"" in descriptor_text
    trusted = driver.vault().parent / "local" / "sync" / "trusted.toml"
    assert trusted.exists()
    assert "ssh-ed25519 " in trusted.read_text()

    commit = run_git(
        ["--git-dir", str(bare), "cat-file", "commit", "main"], cwd=isolated_home
    )
    assert "-----BEGIN SSH SIGNATURE-----" in commit

    attacker = isolated_home / "attacker"
    run_git(["clone", "-b", "main", str(bare), str(attacker)], cwd=isolated_home)
    run_git(["config", "user.name", "Mallory"], cwd=attacker)
    run_git(["config", "user.email", "mallory@example.com"], cwd=attacker)
    _write(attacker / "knowledge" / "team" / "evil.md", "unsigned change\n")
    run_git(["add", "."], cwd=attacker)
    run_git(["commit", "-m", "unsigned malicious commit"], cwd=attacker)
    run_git(["push", "origin", "HEAD:main"], cwd=attacker)

    blocked = driver.cli("sync", "now", "--json")
    assert blocked.exit_code == 1
    assert "unverified" in (blocked.stderr + blocked.stdout).lower()
    status = driver.cli("sync", "status", "--json").json()
    assert any(item["kind"] == "unverified" for item in status["needs_you"])
    assert status["state"] == "remote_error"


@requires("sync.mvp")
def test_sync_pairing_sas_hpke_keyshare_consumed(
    driver, isolated_home: Path, home_factory, driver_factory, fake_agents
) -> None:
    bare = _bare(isolated_home)
    assert driver.cli("sync", "remote", "set", str(bare), "--json").exit_code == 0
    _write(driver.vault() / "knowledge" / "team" / "README.md", "# Team\n")
    secret_value = "pairing-secret-value-123456"
    assert driver.cli(
        "secret", "set", "pair_secret", "--stdin", "--json", stdin=secret_value
    ).exit_code == 0
    assert driver.cli("sync", "now", "--json").exit_code == 0
    fp_first = driver.cli("secret", "key", "fingerprint", "--json").json()["fingerprint"]

    second_home = home_factory()
    second_cm = driver_factory.start(second_home, extra_env=fake_agents.env_vars)
    second = second_cm.__enter__()
    try:
        joined = second.cli("sync", "join", str(bare), "--json")
        assert joined.exit_code == 0, joined.stderr
        assert joined.json()["status"]["key_state"] == "differs"
        # Join must NOT blind-trust peer descriptors from the unverified remote tree.
        first_state = (
            driver.vault().parent / "local" / "sync" / "state.toml"
        ).read_text()
        first_id_match = re.search(r'machine_id = "([^"]+)"', first_state)
        assert first_id_match, first_state
        first_machine_id = first_id_match.group(1)
        second_trusted_path = second.vault().parent / "local" / "sync" / "trusted.toml"
        assert first_machine_id not in second_trusted_path.read_text()

        # BLK-05: the first Mac must not auto-trust the untrusted signed join commit.
        blocked_join = driver.cli("sync", "now", "--json")
        assert blocked_join.exit_code == 1, blocked_join.stderr + blocked_join.stdout
        assert "unverified" in (blocked_join.stderr + blocked_join.stdout).lower()
        status_after_join = driver.cli("sync", "status", "--json").json()
        assert status_after_join["state"] == "remote_error"
        assert any(
            item["kind"] == "unverified"
            for item in status_after_join["needs_you"]
        ), status_after_join
        second_state = (
            second.vault().parent / "local" / "sync" / "state.toml"
        ).read_text()
        second_id_match = re.search(r'machine_id = "([^"]+)"', second_state)
        assert second_id_match, second_state
        second_machine_id = second_id_match.group(1)
        trusted_path = driver.vault().parent / "local" / "sync" / "trusted.toml"
        assert second_machine_id not in trusted_path.read_text()

        fp_second = second.cli("secret", "key", "fingerprint", "--json").json()["fingerprint"]
        assert fp_second != fp_first
        requested = second.cli("sync", "pair", "--json")
        assert requested.exit_code == 0, requested.stderr + requested.stdout
        data = requested.json()
        request_id = data["request_id"]
        assert data["ok"] is True
        assert data["codes"], data
        expected_code = data["codes"][0]["code"]
        assert re.fullmatch(r"\d{6}", expected_code)

        # The request commit arrives via fetch, but remains unmerged/untrusted.
        fetched = driver.cli("sync", "now", "--json")
        assert fetched.exit_code == 1, fetched.stderr + fetched.stdout
        assert "unverified" in (fetched.stderr + fetched.stdout).lower()
        assert request_id not in trusted_path.read_text()
        listed = driver.cli("sync", "pair", "--list", "--json")
        assert listed.exit_code == 0, listed.stderr
        pending = listed.json()["requests"]
        target = next(item for item in pending if item["request_id"] == request_id)
        assert target["code"] == expected_code

        # CLI intentionally forbids `sync approve` (hardware presence / Axrel.app only).
        cli_approve = driver.cli("sync", "approve", request_id, "--json")
        assert cli_approve.exit_code == 2

        with _uds(driver) as http:
            approved_resp = http.post(f"/v1/sync/pair/{request_id}/approve", json={})
            assert approved_resp.status_code == 200, approved_resp.text
            approved_json = approved_resp.json()
        assert approved_json["code"] == expected_code
        keyshare_rel = f".axrel/keyshares/{request_id}.bin"
        assert keyshare_rel in approved_json["keyshare_path"] or Path(
            approved_json["keyshare_path"]
        ).name == f"{request_id}.bin"
        tree = run_git(
            ["--git-dir", str(bare), "ls-tree", "-r", "--name-only", "main"],
            cwd=isolated_home,
        )
        assert keyshare_rel in tree
        assert f".axrel/keyshares/{request_id}.request.json" not in tree
        trusted_first = (driver.vault().parent / "local" / "sync" / "trusted.toml").read_text()
        assert request_id in trusted_first

        # Automatic `sync now` must NOT auto-trust the approving peer before explicit consume.
        untrusted_now = second.cli("sync", "now", "--json")
        assert untrusted_now.exit_code == 1, untrusted_now.stderr + untrusted_now.stdout
        assert "unverified" in (untrusted_now.stderr + untrusted_now.stdout).lower()
        assert first_machine_id not in second_trusted_path.read_text()

        consumed = second.cli("sync", "pair", "--consume", "--json")
        assert consumed.exit_code == 0, consumed.stderr + consumed.stdout
        assert consumed.json()["consumed"] is True
        assert first_machine_id in second_trusted_path.read_text()
        assert (
            second.cli("secret", "key", "fingerprint", "--json").json()["fingerprint"]
            == fp_first
        )
        status = second.cli("sync", "status", "--json").json()
        assert status["key_state"] == "same"
        assert not any(item["kind"] == "key_differs" for item in status["needs_you"])
        assert not (second.vault() / ".axrel" / "keyshares" / f"{request_id}.bin").exists()
        tree = run_git(
            ["--git-dir", str(bare), "ls-tree", "-r", "--name-only", "main"],
            cwd=isolated_home,
        )
        assert keyshare_rel not in tree
        trusted_second = (second.vault().parent / "local" / "sync" / "trusted.toml").read_text()
        assert "ssh-ed25519 " in trusted_second
        with _uds(second) as http:
            revealed = http.post("/v1/secrets/pair_secret/reveal", json={})
            assert revealed.status_code == 200, revealed.text
            assert revealed.json()["value"] == secret_value
    finally:
        second_cm.__exit__(None, None, None)


@requires("sync.mvp")
def test_sync_rotate_key_reencrypts_secrets_and_updates_metadata(
    driver, isolated_home: Path
) -> None:
    bare = _bare(isolated_home)
    assert driver.cli("sync", "remote", "set", str(bare), "--json").exit_code == 0
    _write(driver.vault() / "knowledge" / "team" / "README.md", "# Team\n")
    secret_value = "rotate-secret-value-654321"
    assert driver.cli(
        "secret", "set", "rotate_secret", "--stdin", "--json", stdin=secret_value
    ).exit_code == 0
    old_fp = driver.cli("secret", "key", "fingerprint", "--json").json()["fingerprint"]
    assert driver.cli("sync", "now", "--json").exit_code == 0

    rotated = driver.cli("sync", "rotate-key", "--json")
    assert rotated.exit_code == 0, rotated.stderr + rotated.stdout
    data = rotated.json()
    assert data["ok"] is True
    assert data["previous_fingerprint"] == old_fp
    assert data["fingerprint"] != old_fp
    assert data["secrets_reencrypted"] >= 1
    new_fp = data["fingerprint"]
    assert driver.cli("secret", "key", "fingerprint", "--json").json()["fingerprint"] == new_fp
    meta_text = (driver.vault() / ".axrel" / "vault.toml").read_text()
    assert f'key_fingerprint = "{new_fp}"' in meta_text
    machine_text = next((driver.vault() / ".axrel" / "machines").glob("*.toml")).read_text()
    assert f'key_fingerprint = "{new_fp}"' in machine_text
    status = driver.cli("sync", "status", "--json").json()
    assert status["key_state"] == "same"
    with _uds(driver) as http:
        revealed = http.post("/v1/secrets/rotate_secret/reveal", json={})
        assert revealed.status_code == 200, revealed.text
        assert revealed.json()["value"] == secret_value
    # The follow-up round pushed the rotated metadata.
    remote_meta = run_git(
        ["--git-dir", str(bare), "show", "main:.axrel/vault.toml"], cwd=isolated_home
    )
    assert f'key_fingerprint = "{new_fp}"' in remote_meta


@requires("sync.mvp")
def test_rotate_key_without_sync_configured_succeeds(driver) -> None:
    """Rotating the master key on a local-only Mac (no Sync remote or vault.toml) must succeed cleanly."""
    secret_value = "local-only-rotate-secret-987654"
    assert driver.cli(
        "secret", "set", "local_rotate_secret", "--stdin", "--json", stdin=secret_value
    ).exit_code == 0
    assert not (driver.vault() / ".axrel" / "vault.toml").exists()
    old_fp = driver.cli("secret", "key", "fingerprint", "--json").json()["fingerprint"]

    rotated = driver.cli("sync", "rotate-key", "--json")
    assert rotated.exit_code == 0, rotated.stderr + rotated.stdout
    data = rotated.json()
    assert data["ok"] is True
    assert data["previous_fingerprint"] == old_fp
    assert data["fingerprint"] != old_fp
    assert data["secrets_reencrypted"] >= 1
    assert not (driver.vault().parent / "local" / "policy" / "rotation-in-progress.json").exists()

    with _uds(driver) as http:
        revealed = http.post("/v1/secrets/local_rotate_secret/reveal", json={})
        assert revealed.status_code == 200, revealed.text
        assert revealed.json()["value"] == secret_value
