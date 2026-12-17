"""Smoke: secret CRUD and zero plaintext leakage."""

from __future__ import annotations

import secrets

from capabilities import requires


@requires("core.secrets_crud")
def test_secret_crud_zero_plaintext_leak(driver) -> None:
    value = "sk-" + secrets.token_urlsafe(24)
    set_res = driver.cli("secret", "set", "demo_token", "--stdin", "--json", stdin=value)
    assert set_res.exit_code == 0, set_res.stderr
    payload = set_res.json()
    assert payload["uri"] == "secret://demo_token"
    assert payload["ok"] is True
    assert value not in set_res.stdout + set_res.stderr

    list_res = driver.cli("secret", "list", "--json")
    assert list_res.exit_code == 0, list_res.stderr
    assert "secret://demo_token" in list_res.json()["secrets"]
    assert value not in list_res.stdout + list_res.stderr

    # Plaintext never appears in the daemon log or on disk under the vault.
    assert value not in driver.daemon_log_tail(10_000)
    for path in driver.vault().rglob("*"):
        if path.is_file() and ".git" not in path.parts:
            assert value.encode() not in path.read_bytes(), path

    rm_res = driver.cli("secret", "rm", "demo_token", "--json")
    assert rm_res.exit_code == 0, rm_res.stderr
    assert rm_res.json()["ok"] is True
    assert value not in rm_res.stdout + rm_res.stderr
    assert "secret://demo_token" not in driver.cli("secret", "list", "--json").json()["secrets"]

    again = driver.cli("secret", "rm", "demo_token", "--json")
    assert again.exit_code != 0
    assert again.stderr.strip()
