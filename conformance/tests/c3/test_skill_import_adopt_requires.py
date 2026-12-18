"""C3: skill import (folder/zip/tar.gz/git), non-destructive adopt and requires checks."""

from __future__ import annotations

import io
import json
import os
import socket
import stat
import subprocess
import tarfile
import time
import zipfile
from pathlib import Path

from capabilities import requires
from drivers.base import free_port
from tests.helpers import run_git


def _write_skill(root: Path, name: str, description: str = "Demo skill", extra: str = "") -> Path:
    root.mkdir(parents=True, exist_ok=True)
    (root / "SKILL.md").write_text(
        f"---\nname: {name}\ndescription: {description}\n{extra}---\n\n# {name}\n"
    )
    return root


def _zip_bytes(entries: list[tuple[str, bytes, int | None]]) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as zf:
        for name, data, mode in entries:
            info = zipfile.ZipInfo(name)
            if mode is not None:
                info.external_attr = (mode & 0xFFFF) << 16
            zf.writestr(info, data)
    return buf.getvalue()


@requires("skill.import_local_archive_git")
def test_import_folder_archives_git_and_unsafe_archives(driver, isolated_home: Path) -> None:
    src = isolated_home / "sources"
    folder = _write_skill(src / "folder-skill", "folder-skill")
    (folder / "notes.md").write_text("notes\n")
    (folder / "__MACOSX").mkdir()
    (folder / "__MACOSX" / "junk").write_text("junk")

    dry = driver.cli("skill", "import", str(folder), "--dry-run", "--json")
    assert dry.exit_code == 0, dry.stderr
    assert dry.json()["dry_run"] is True
    assert dry.json()["candidates"][0]["valid"] is True
    assert not (driver.vault() / "skills" / "folder-skill").exists()

    imported = driver.cli("skill", "import", str(folder), "--json")
    assert imported.exit_code == 0, imported.stderr
    assert imported.json()["skills"][0]["name"] == "folder-skill"
    target = driver.vault() / "skills" / "folder-skill"
    assert (target / "SKILL.md").is_file()
    assert not (target / "__MACOSX").exists()

    conflict = driver.cli("skill", "import", str(folder), "--json")
    assert conflict.exit_code != 0
    assert "skill_already_exists" in conflict.stderr + conflict.stdout
    replaced = driver.cli("skill", "import", str(folder), "--replace", "--json")
    assert replaced.exit_code == 0, replaced.stderr
    renamed = driver.cli("skill", "import", str(folder), "--name", "folder-renamed", "--json")
    assert renamed.exit_code == 0, renamed.stderr
    assert (driver.vault() / "skills" / "folder-renamed" / "SKILL.md").is_file()

    # Zip archive with nested skill folder + junk ignore.
    zip_path = isolated_home / "skills.zip"
    zip_path.write_bytes(
        _zip_bytes(
            [
                ("__MACOSX/._junk", b"x", None),
                ("bundle/zip-skill/SKILL.md", b"---\nname: zip-skill\ndescription: Zip skill\n---\n", None),
                ("bundle/zip-skill/a.txt", b"hello", None),
            ]
        )
    )
    zres = driver.cli("skill", "import", str(zip_path), "--json")
    assert zres.exit_code == 0, zres.stderr
    assert zres.json()["skills"][0]["name"] == "zip-skill"

    # Unsafe zip entries (traversal + symlink) and oversized declared content rejected.
    bad_zip = isolated_home / "bad.zip"
    bad_zip.write_bytes(
        _zip_bytes(
            [
                ("../escape.txt", b"nope", None),
                ("link", b"/etc/passwd", stat.S_IFLNK | 0o777),
            ]
        )
    )
    bad = driver.cli("skill", "import", str(bad_zip), "--json")
    assert bad.exit_code != 0
    assert "archive_unsafe_entries" in bad.stderr + bad.stdout

    big_zip = isolated_home / "big.zip"
    big_zip.write_bytes(_zip_bytes([("big/blob.bin", b"0" * (51 * 1024 * 1024), None)]))
    big = driver.cli("skill", "import", str(big_zip), "--json")
    assert big.exit_code != 0
    assert "size_limit_exceeded" in big.stderr + big.stdout

    # tar.gz archive import and symlink rejection.
    tgz_path = isolated_home / "skills.tar.gz"
    with tarfile.open(tgz_path, "w:gz") as tf:
        data = b"---\nname: tgz-skill\ndescription: Tgz skill\n---\n"
        info = tarfile.TarInfo("nested/tgz-skill/SKILL.md")
        info.size = len(data)
        tf.addfile(info, io.BytesIO(data))
    tres = driver.cli("skill", "import", str(tgz_path), "--json")
    assert tres.exit_code == 0, tres.stderr
    assert tres.json()["skills"][0]["name"] == "tgz-skill"

    bad_tgz = isolated_home / "bad.tar.gz"
    with tarfile.open(bad_tgz, "w:gz") as tf:
        info = tarfile.TarInfo("evil-link")
        info.type = tarfile.SYMTYPE
        info.linkname = "/etc/passwd"
        tf.addfile(info)
    bt = driver.cli("skill", "import", str(bad_tgz), "--json")
    assert bt.exit_code != 0
    assert "archive_unsafe_entries" in bt.stderr + bt.stdout

    # Local file:// URLs are rejected by the Git protocol allowlist.
    repo = isolated_home / "skill-repo"
    repo.mkdir(parents=True)
    run_git(["init", "-b", "main"], cwd=repo)
    _write_skill(repo / "skills" / "git-skill", "git-skill", "Git skill")
    (repo / "README.md").write_text("repo\n")
    run_git(["add", "-A"], cwd=repo)
    run_git(["commit", "-m", "add skill"], cwd=repo)
    file_url = f"file://{repo}"
    file_res = driver.cli(
        "skill", "import", file_url, "--ref", "main", "--subpath", "skills/git-skill", "--json"
    )
    assert file_res.exit_code != 0, file_res.stdout
    file_msg = (file_res.stderr + file_res.stdout).lower()
    assert "protocol" in file_msg or "file" in file_msg, file_msg

    # Legitimate git:// import over loopback with --ref and --subpath.
    bare_repo = isolated_home / "skill-repo.git"
    run_git(["clone", "--bare", str(repo), str(bare_repo)], cwd=isolated_home)
    port = free_port()
    daemon_env = {
        "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
        "HOME": str(isolated_home),
        "GIT_CONFIG_GLOBAL": "/dev/null",
        "GIT_CONFIG_NOSYSTEM": "1",
        "LANG": "en_US.UTF-8",
        "LC_ALL": "en_US.UTF-8",
    }
    git_daemon = subprocess.Popen(
        [
            "git", "daemon",
            "--listen=127.0.0.1",
            f"--port={port}",
            "--reuseaddr",
            "--export-all",
            f"--base-path={isolated_home}",
            str(isolated_home),
        ],
        env=daemon_env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    try:
        deadline = time.monotonic() + 10.0
        ready = False
        while time.monotonic() < deadline:
            if git_daemon.poll() is not None:
                out, err = git_daemon.communicate(timeout=5)
                raise AssertionError(
                    f"git daemon exited early ({git_daemon.returncode}): {out} {err}"
                )
            try:
                with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                    ready = True
                    break
            except OSError:
                time.sleep(0.05)
        assert ready, "git daemon did not start listening on loopback"
        git_url = f"git://127.0.0.1:{port}/skill-repo.git"
        git_res = driver.cli(
            "skill", "import", git_url, "--ref", "main", "--subpath", "skills/git-skill", "--json"
        )
        assert git_res.exit_code == 0, git_res.stderr
        assert git_res.json()["skills"][0]["name"] == "git-skill"
        assert (driver.vault() / "skills" / "git-skill" / "SKILL.md").is_file()
    finally:
        git_daemon.terminate()
        try:
            git_daemon.wait(timeout=5)
        except subprocess.TimeoutExpired:
            git_daemon.kill()
            git_daemon.wait(timeout=5)

    # Credentials, ext:: protocol and option-like sources are rejected.
    for source in ("https://user:pass@example.com/repo.git", "ext::sh -c id", "-oops"):
        bad_src = driver.cli("skill", "import", source, "--json")
        assert bad_src.exit_code != 0, source


@requires("skill.adopt", "skill.requires_check")
def test_adopt_unmanaged_skills_and_requires_check(driver, isolated_home: Path) -> None:
    claude_skills = isolated_home / ".claude" / "skills"
    hand = _write_skill(claude_skills / "hand-skill", "hand-skill", "Hand written")
    (hand / "extra.md").write_text("extra\n")
    external = isolated_home / "outside-skill"
    _write_skill(external, "outside-skill")
    (claude_skills / "foreign-link").symlink_to(external)

    scanned = driver.cli("skill", "unmanaged", "--agent", "claude", "--json")
    assert scanned.exit_code == 0, scanned.stderr
    entries = {e["dir_name"]: e for e in scanned.json()["skills"]}
    assert entries["hand-skill"]["valid"] is True
    assert entries["foreign-link"]["foreign_link"] is True

    foreign_adopt = driver.cli("skill", "adopt", "claude", "foreign-link", "--json")
    assert foreign_adopt.exit_code != 0
    assert "foreign_link_not_adoptable" in foreign_adopt.stderr + foreign_adopt.stdout

    adopted = driver.cli(
        "skill", "adopt", "claude", "hand-skill", "--rename", "renamed-skill", "--json"
    )
    assert adopted.exit_code == 0, adopted.stderr
    payload = adopted.json()
    assert payload["name"] == "renamed-skill"
    assert payload["renamed"] is True
    vault_skill = driver.vault() / "skills" / "renamed-skill"
    assert (vault_skill / "SKILL.md").is_file()
    assert (vault_skill / "extra.md").read_text() == "extra\n"
    link = claude_skills / "renamed-skill"
    assert link.is_symlink() and link.resolve() == vault_skill.resolve()
    assert not (claude_skills / "hand-skill").exists()
    assert Path(payload["backup_path"]).is_dir()
    assert "name: renamed-skill" in (vault_skill / "SKILL.md").read_text()

    # requires: commands (without executing), secrets presence (no plaintext), tools.
    req_dir = _write_skill(
        driver.vault() / "skills" / "requires-demo",
        "requires-demo",
        "Needs dependencies",
        "requires:\n  commands:\n    - sh\n    - definitely-missing-command-xyz\n  secrets: [present-token, missing-token]\n  tools: [absent-tool]\nmetadata:\n  layer: domain\n  phase: P2\n",
    )
    assert req_dir.is_dir()
    secret_value = "requires-secret-plaintext-value"
    assert driver.cli("secret", "set", "present-token", "--stdin", "--json", stdin=secret_value).exit_code == 0
    checked = driver.cli("skill", "check", "requires-demo", "--json")
    assert checked.exit_code == 0, checked.stderr
    result = checked.json()
    assert result["missing_commands"] == ["definitely-missing-command-xyz"]
    assert result["missing_secrets"] == ["missing-token"]
    assert result["missing_tools"] == ["absent-tool"]
    assert secret_value not in checked.stdout + checked.stderr
    skill_item = result["skills"][0]
    assert skill_item["requires"]["commands"] == ["sh", "definitely-missing-command-xyz"]
    listed = driver.cli("skill", "list", "--json").json()["skills"]
    by_name = {s["name"]: s for s in listed}
    assert by_name["requires-demo"]["layer"] == "domain"
    assert by_name["requires-demo"]["phase"] == "P2"
    assert by_name["requires-demo"]["enabled"] is True
    disabled = driver.cli("skill", "disable", "requires-demo", "--json")
    assert disabled.exit_code == 0, disabled.stderr
    listed_after = {s["name"]: s for s in driver.cli("skill", "list", "--json").json()["skills"]}
    assert listed_after["requires-demo"]["enabled"] is False
