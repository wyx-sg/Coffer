"""C2: `coffer run` controlled injection/masking and encrypted master key backup/import."""

from __future__ import annotations

import json
import os
import re
import shutil
import stat
import sys
from pathlib import Path

import httpx

from capabilities import requires


def _uds(driver) -> httpx.Client:
    sock = driver.vault().parent / "run" / "daemon.sock"
    transport = httpx.HTTPTransport(uds=str(sock))
    return httpx.Client(transport=transport, base_url="http://localhost", timeout=10.0)


@requires("secret.run_masking")
def test_run_binding_gate_stream_masking_and_exit_codes(driver, isolated_home: Path) -> None:
    secret_value = "demo-super-secret-value-123456"
    set_res = driver.cli("secret", "set", "demo_token", "--stdin", "--json", stdin=secret_value)
    assert set_res.exit_code == 0, set_res.stderr
    script = isolated_home / "emit_secret.py"
    script.write_text(
        "import os, sys, time\n"
        "v = os.environ['DEMO_TOKEN']\n"
        "sys.stdout.write('prefix ' + v[:7]); sys.stdout.flush()\n"
        "time.sleep(0.08)\n"
        "sys.stdout.write(v[7:] + ' suffix\\n'); sys.stdout.flush()\n"
        "sys.stderr.write('error line with ' + v + '\\n'); sys.stderr.flush()\n"
    )
    command = ["--", sys.executable, str(script)]

    blocked = driver.cli(
        "--json", "run", "--secret", "DEMO_TOKEN=secret://demo_token", *command
    )
    assert blocked.exit_code != 0
    envelope = json.loads(blocked.stderr.strip().splitlines()[-1])
    assert envelope["error_code"] == "approval_required"
    approval_id = re.search(r"apr-\d+", envelope["message"]).group(0)
    listed = driver.cli("approval", "list", "--json")
    assert listed.exit_code == 0, listed.stderr
    pending_item = next(i for i in listed.json()["pending"] if i["id"] == approval_id)
    assert "local process" in pending_item["summary"]
    assert "coffer run" in pending_item["summary"]
    with _uds(driver) as http:
        resolved = http.post(
            f"/v1/approvals/{approval_id}/resolve",
            json={"approved": True, "resolved_by": "tty"},
        )
        assert resolved.status_code == 200, resolved.text

    ran = driver.cli("run", "--secret", "DEMO_TOKEN=secret://demo_token", *command)
    assert ran.exit_code == 0, ran.stderr
    assert "prefix " in ran.stdout and " suffix" in ran.stdout
    assert "***" in ran.stdout and "***" in ran.stderr
    assert secret_value not in ran.stdout + ran.stderr
    assert "prefix ***" in ran.stdout

    # `--env-file` and ambient env priorities work with the same bound secret.
    env_file = isolated_home / "run.env"
    env_file.write_text("# comment\nFILE_DEMO=secret://demo_token\n")
    via_file = driver.cli(
        "run", "--env-file", str(env_file), "--",
        sys.executable, "-c", "import os,sys; sys.stdout.write(os.environ['FILE_DEMO'])",
    )
    assert via_file.exit_code == 0, via_file.stderr
    assert via_file.stdout.strip() == "***"

    # Child exit codes are propagated and invalid bindings fail before daemon spawn.
    exit_code = driver.cli(
        "run", "--secret", "DEMO_TOKEN=secret://demo_token", "--",
        sys.executable, "-c", "raise SystemExit(7)",
    )
    assert exit_code.exit_code == 7
    bad_binding = driver.cli(
        "run", "--secret", "1BAD=secret://demo_token", "--", sys.executable, "-c", "pass"
    )
    assert bad_binding.exit_code != 0
    assert "invalid_env_name" in bad_binding.stderr


@requires("secret.master_key_backup")
def test_master_key_backup_preview_and_cross_machine_import(
    driver, driver_factory, isolated_home: Path
) -> None:
    first_fp = driver.cli("secret", "key", "fingerprint", "--json")
    assert first_fp.exit_code == 0, first_fp.stderr
    fp1 = first_fp.json()["fingerprint"]
    assert re.fullmatch(r"[0-9a-f]{12}", fp1)

    secret_value = "cross-machine-secret-value-987654"
    assert driver.cli("secret", "set", "backup_token", "--stdin", "--json", stdin=secret_value).exit_code == 0
    backup_file = isolated_home / "coffer-master-key.cfk"
    exported = driver.cli(
        "--json", "secret", "key", "export",
        "--out", str(backup_file), "--passphrase-stdin",
        stdin="correct-horse-battery",
    )
    assert exported.exit_code == 0, exported.stderr
    export_json = exported.json()
    assert export_json["fingerprint"] == fp1
    assert export_json["written_path"] == str(backup_file)
    assert stat.S_IMODE(os.stat(backup_file).st_mode) == 0o600
    backup_text = backup_file.read_text()
    parsed = json.loads(backup_text)
    assert parsed["coffer_master_key_backup"] == 2
    assert parsed["kdf"]["name"] == "argon2id"
    assert parsed["cipher"] == "xchacha20-poly1305"
    assert parsed["fingerprint"] == fp1

    overwrite = driver.cli(
        "--json", "secret", "key", "export",
        "--out", str(backup_file), "--passphrase-stdin",
        stdin="correct-horse-battery",
    )
    assert overwrite.exit_code != 0
    assert "file_exists" in overwrite.stderr

    preview = driver.cli("secret", "key", "preview", str(backup_file), "--json")
    assert preview.exit_code == 0, preview.stderr
    preview_json = preview.json()
    assert preview_json["matches_current"] is True
    assert preview_json["protected"] is True
    assert preview_json["file_fingerprint"] == fp1

    second_home = isolated_home.parent / f"{isolated_home.name}-b"
    second_home.mkdir(parents=True, exist_ok=True)
    try:
        with driver_factory.start(second_home) as second:
            fp2 = second.cli("secret", "key", "fingerprint", "--json").json()["fingerprint"]
            assert fp2 != fp1
            # Copy an encrypted secret file from machine 1 before importing the key.
            source_secret = driver.vault() / "secrets" / "backup_token.enc"
            target_dir = second.vault() / "secrets"
            target_dir.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source_secret, target_dir / "backup_token.enc")

            cross_preview = second.cli("secret", "key", "preview", str(backup_file), "--json").json()
            assert cross_preview["matches_current"] is False
            assert cross_preview["current_fingerprint"] == fp2

            wrong = second.cli(
                "--json", "secret", "key", "import", str(backup_file),
                "--passphrase-stdin", stdin="wrong-passphrase",
            )
            assert wrong.exit_code != 0
            assert "backup_decrypt_failed" in wrong.stderr
            assert second.cli("secret", "key", "fingerprint", "--json").json()["fingerprint"] == fp2

            imported = second.cli(
                "--json", "secret", "key", "import", str(backup_file),
                "--passphrase-stdin", stdin="correct-horse-battery",
            )
            assert imported.exit_code == 0, imported.stderr
            result = imported.json()
            assert result["fingerprint"] == fp1
            assert result["replaced"] is True
            assert result["readable_count"] >= 1
            assert result["locked_refs"] == []
            assert second.cli("secret", "key", "fingerprint", "--json").json()["fingerprint"] == fp1
            assert "secret://backup_token" in second.cli("secret", "list", "--json").json()["secrets"]
            # Previous key is preserved under a fingerprint-suffixed backup item/file.
            prev = list((second_home / ".coffer-v2" / "local").glob(f"master.key.prev.{fp2}"))
            assert len(prev) == 1
    finally:
        shutil.rmtree(second_home, ignore_errors=True)
