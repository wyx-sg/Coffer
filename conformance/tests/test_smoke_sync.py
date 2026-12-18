"""Multi-machine sync MVP: conflicts, plaintext hold, deletion breaker, rollback guard."""

from __future__ import annotations

from pathlib import Path

from capabilities import requires
from tests.helpers import run_git

import httpx


def _write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


def _bare(isolated_home: Path) -> Path:
    bare = isolated_home / "remote.git"
    run_git(["init", "--bare", str(bare)], cwd=isolated_home)
    return bare


def _uds(sock: Path):
    return httpx.Client(transport=httpx.HTTPTransport(uds=str(sock)), base_url="http://localhost", timeout=15.0)


def _start_pair(driver, isolated_home: Path, home_factory, driver_factory, fake_agents):
    bare = _bare(isolated_home)
    res = driver.cli("sync", "remote", "set", str(bare), "--json")
    assert res.exit_code == 0, res.stderr
    _write(driver.vault() / "knowledge" / "team" / "README.md", "# Team\n")
    _write(driver.vault() / "knowledge" / "team" / "doc.md", "base content\n")
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr
    second_home = home_factory()
    second_cm = driver_factory.start(second_home, extra_env=fake_agents.env_vars)
    second = second_cm.__enter__()
    joined = second.cli("sync", "join", str(bare), "--json")
    assert joined.exit_code == 0, joined.stderr
    # Bring first Mac up to date with the join commit so both share one base.
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr
    return bare, second, second_cm


@requires("sync.mvp")
def test_sync_conflict_newer_wins_review_and_resolve(
    driver, isolated_home: Path, home_factory, driver_factory, fake_agents
) -> None:
    bare, second, second_cm = _start_pair(driver, isolated_home, home_factory, driver_factory, fake_agents)
    try:
        doc = driver.vault() / "knowledge" / "team" / "doc.md"
        _write(doc, "first mac edit\n")
        first_now = driver.cli("sync", "now", "--json")
        assert first_now.exit_code == 0, first_now.stderr
        assert first_now.json()["round"]["pushed"] is True

        second_doc = second.vault() / "knowledge" / "team" / "doc.md"
        _write(second_doc, "second mac edit\n")
        second_now = second.cli("sync", "now", "--json")
        assert second_now.exit_code == 0, second_now.stderr
        data = second_now.json()
        assert data["round"]["status"] == "ok"
        assert data["round"]["conflicts_new"] == 1
        assert data["status"]["conflicts_count"] == 1
        needs = data["status"]["needs_you"]
        assert any(item["kind"] == "conflict" for item in needs)
        conflict_id = next(item["id"] for item in needs if item["kind"] == "conflict")
        assert second_doc.read_text() in ("first mac edit\n", "second mac edit\n")

        sock = second.vault().parent / "run" / "daemon.sock"
        with _uds(sock) as http:
            detail = http.get(f"/v1/sync/conflicts/{conflict_id}")
            assert detail.status_code == 200, detail.text
            body = detail.json()
            assert body["conflict"]["path"] == "knowledge/team/doc.md"
            assert {body["current_text"], body["other_text"]} == {"first mac edit\n", "second mac edit\n"}
            other_text = body["other_text"]
            resolved = http.post(
                f"/v1/sync/conflicts/{conflict_id}/resolve",
                json={"choice": "other", "expected_head": data["status"]["head"]},
            )
            assert resolved.status_code == 200, resolved.text
        assert second_doc.read_text() == other_text
        after = second.cli("sync", "now", "--json")
        assert after.exit_code == 0, after.stderr
        assert after.json()["status"]["conflicts_count"] == 0
        final_first = driver.cli("sync", "now", "--json")
        assert final_first.exit_code == 0, final_first.stderr
        assert doc.read_text() == other_text
        assert not list(second.vault().glob(".coffer/conflicts/*.toml"))
    finally:
        second_cm.__exit__(None, None, None)


@requires("sync.mvp")
def test_sync_plaintext_hold_blocks_commit_and_allow_whitelists(
    driver, isolated_home: Path
) -> None:
    bare = _bare(isolated_home)
    res = driver.cli("sync", "remote", "set", str(bare), "--json")
    assert res.exit_code == 0, res.stderr
    token = "ghp_" + "A1b2C3d4E5f6G7h8I9j0K1l2"
    leak = driver.vault() / "knowledge" / "team" / "leak.md"
    _write(leak, f"# Leak\n\nkey: {token}\n")
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr
    status = driver.cli("sync", "status", "--json").json()
    assert any(item["kind"] == "plaintext_hold" for item in status["needs_you"])
    assert any(hold["kind"] == "plaintext" for hold in driver.cli("sync", "holds", "--json").json()["holds"])
    history_text = run_git(["--git-dir", str(bare), "log", "--all", "-p"], cwd=isolated_home, extra_env={"HOME": str(isolated_home)})
    assert token not in history_text

    hold_id = next(
        hold["id"]
        for hold in driver.cli("sync", "holds", "--json").json()["holds"]
        if hold["kind"] == "plaintext"
    )
    allowed = driver.cli("sync", "hold", hold_id, "--allow", "--json")
    assert allowed.exit_code == 0, allowed.stderr
    status2 = driver.cli("sync", "status", "--json").json()
    assert not any(item["kind"] == "plaintext_hold" for item in status2["needs_you"])
    # The whitelisted blob was committed/pushed by the follow-up round.
    history_text = run_git(["--git-dir", str(bare), "log", "--all", "-p"], cwd=isolated_home, extra_env={"HOME": str(isolated_home)})
    assert token in history_text


@requires("sync.mvp")
def test_sync_deletion_breaker_holds_restore_then_apply(
    driver, isolated_home: Path
) -> None:
    bare = _bare(isolated_home)
    res = driver.cli("sync", "remote", "set", str(bare), "--json")
    assert res.exit_code == 0, res.stderr
    docs = driver.vault() / "knowledge" / "many"
    _write(docs / "README.md", "# Many\n")
    for index in range(25):
        _write(docs / f"doc-{index:02d}.md", f"# Doc {index}\n")
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr

    for index in range(21):
        (docs / f"doc-{index:02d}.md").unlink()
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr
    status = driver.cli("sync", "status", "--json").json()
    hold = next(item for item in status["needs_you"] if item["kind"] == "outbound_deletion_hold")
    assert "deleted 21" in hold["title"]
    # Other files are untouched remotely.
    tree = run_git(["--git-dir", str(bare), "ls-tree", "-r", "--name-only", "main"], cwd=isolated_home)
    assert "knowledge/many/doc-00.md" in tree
    assert "knowledge/many/doc-24.md" in tree

    restored = driver.cli("sync", "hold", hold["id"], "--restore", "--json")
    assert restored.exit_code == 0, restored.stderr
    assert (docs / "doc-00.md").exists()
    assert not any(
        item["kind"] == "outbound_deletion_hold"
        for item in driver.cli("sync", "status", "--json").json()["needs_you"]
    )

    for index in range(21):
        (docs / f"doc-{index:02d}.md").unlink()
    driver.cli("sync", "now", "--json")
    status = driver.cli("sync", "status", "--json").json()
    hold = next(item for item in status["needs_you"] if item["kind"] == "outbound_deletion_hold")
    applied = driver.cli("sync", "hold", hold["id"], "--apply", "--json")
    assert applied.exit_code == 0, applied.stderr
    tree = run_git(["--git-dir", str(bare), "ls-tree", "-r", "--name-only", "main"], cwd=isolated_home)
    assert "knowledge/many/doc-00.md" not in tree
    assert "knowledge/many/doc-24.md" in tree


@requires("sync.mvp")
def test_sync_rollback_guard_refuses_rewritten_remote(
    driver, isolated_home: Path
) -> None:
    bare = _bare(isolated_home)
    res = driver.cli("sync", "remote", "set", str(bare), "--json")
    assert res.exit_code == 0, res.stderr
    _write(driver.vault() / "notes" / "one.md", "one\n")
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr
    first_tip = res.json()["round"]["result_commit"]
    _write(driver.vault() / "notes" / "two.md", "two\n")
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr
    # Simulate a force-push/rollback on the remote.
    run_git(["--git-dir", str(bare), "update-ref", "refs/heads/main", first_tip], cwd=isolated_home)
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 1
    assert "remote_rewritten" in (res.stderr + res.stdout)
    status = driver.cli("sync", "status", "--json").json()
    assert any(item["kind"] == "remote_rewritten" for item in status["needs_you"])


@requires("sync.mvp")
def test_sync_conflict_use_other_undo_reopens_record(
    driver, isolated_home: Path, home_factory, driver_factory, fake_agents
) -> None:
    bare, second, second_cm = _start_pair(driver, isolated_home, home_factory, driver_factory, fake_agents)
    try:
        doc = driver.vault() / "knowledge" / "team" / "doc.md"
        _write(doc, "first mac edit\n")
        assert driver.cli("sync", "now", "--json").exit_code == 0
        second_doc = second.vault() / "knowledge" / "team" / "doc.md"
        _write(second_doc, "second mac edit\n")
        res = second.cli("sync", "now", "--json")
        assert res.exit_code == 0, res.stderr
        data = res.json()
        conflict = next(item for item in data["status"]["needs_you"] if item["kind"] == "conflict")
        sock = second.vault().parent / "run" / "daemon.sock"
        with _uds(sock) as http:
            detail = http.get(f"/v1/sync/conflicts/{conflict['id']}")
            assert detail.status_code == 200, detail.text
            body = detail.json()
            original_current = body["current_text"]
            other_text = body["other_text"]
            resolved = http.post(
                f"/v1/sync/conflicts/{conflict['id']}/resolve",
                json={"choice": "other", "expected_head": data["status"]["head"]},
            )
            assert resolved.status_code == 200, resolved.text
            assert second_doc.read_text() == other_text
            assert second.cli("sync", "status", "--json").json()["conflicts_count"] == 0
            undo = http.post(f"/v1/sync/conflicts/{conflict['id']}/undo", json={})
            assert undo.status_code == 200, undo.text
            assert second_doc.read_text() == original_current
            reopened = http.get(f"/v1/sync/conflicts/{conflict['id']}")
            assert reopened.status_code == 200, reopened.text
            reopened_body = reopened.json()
            assert {reopened_body["current_text"], reopened_body["other_text"]} == {
                original_current,
                other_text,
            }
            again = http.post(f"/v1/sync/conflicts/{conflict['id']}/undo", json={})
            assert again.status_code == 404
            assert again.json()["error_code"] == "conflict_undo_unavailable"
        kept = second.cli("sync", "resolve", conflict["id"], "--keep", "--json")
        assert kept.exit_code == 0, kept.stderr
        assert second.cli("sync", "status", "--json").json()["conflicts_count"] == 0
    finally:
        second_cm.__exit__(None, None, None)


@requires("sync.mvp")
def test_sync_default_excludes_backup_work_sql(driver, isolated_home: Path) -> None:
    bare = _bare(isolated_home)
    assert driver.cli("sync", "remote", "set", str(bare), "--json").exit_code == 0
    work_sql = driver.vault() / "backup" / "work.sql"
    work_sql.parent.mkdir(parents=True, exist_ok=True)
    work_sql.write_text("-- work state dump\nCREATE TABLE tasks(id INTEGER);\n")
    _write(driver.vault() / "instructions" / "global.md", "keep me\n")
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr
    assert "backup/work.sql" in (driver.vault() / ".gitignore").read_text()
    tree = run_git(["--git-dir", str(bare), "ls-tree", "-r", "--name-only", "main"], cwd=isolated_home)
    assert "backup/work.sql" not in tree
    assert "instructions/global.md" in tree
    assert work_sql.exists()


@requires("sync.mvp")
def test_sync_large_file_allow_and_keep_local(driver, isolated_home: Path) -> None:
    bare = _bare(isolated_home)
    assert driver.cli("sync", "remote", "set", str(bare), "--json").exit_code == 0
    big = driver.vault() / "notes" / "big.bin"
    big.parent.mkdir(parents=True, exist_ok=True)
    big.write_bytes(b"x" * (10 * 1024 * 1024 + 1))
    _write(driver.vault() / "notes" / "small.md", "small\n")
    assert driver.cli("sync", "now", "--json").exit_code == 0
    status = driver.cli("sync", "status", "--json").json()
    assert any(item["path"] == "notes/big.bin" for item in status["not_synced"])
    sock = driver.vault().parent / "run" / "daemon.sock"
    with _uds(sock) as http:
        allowed = http.post("/v1/sync/excluded/allow-large", json={"path": "notes/big.bin"})
        assert allowed.status_code == 200, allowed.text
        assert allowed.json()["action"] == "allow_large"
    status_after = driver.cli("sync", "status", "--json").json()
    assert not any(item["path"] == "notes/big.bin" for item in status_after["not_synced"])
    assert "notes/big.bin" in (driver.vault() / ".coffer" / "sync.toml").read_text()
    gitignore = (driver.vault() / ".gitignore").read_text()
    assert "notes/big.bin" not in gitignore
    tree = run_git(["--git-dir", str(bare), "ls-tree", "-r", "--name-only", "main"], cwd=isolated_home)
    assert "notes/big.bin" in tree

    keep = driver.vault() / "notes" / "keep.bin"
    keep.write_bytes(b"y" * (10 * 1024 * 1024 + 1))
    assert driver.cli("sync", "now", "--json").exit_code == 0
    status_keep = driver.cli("sync", "status", "--json").json()
    assert any(item["path"] == "notes/keep.bin" for item in status_keep["not_synced"])
    with _uds(sock) as http:
        kept = http.post("/v1/sync/excluded/keep-local", json={"path": "notes/keep.bin"})
        assert kept.status_code == 200, kept.text
        assert kept.json()["action"] == "keep_local"
    assert keep.exists()
    info_exclude = (driver.vault() / ".git" / "info" / "exclude").read_text()
    assert "notes/keep.bin" in info_exclude
    status_after_keep = driver.cli("sync", "status", "--json").json()
    assert not any(item["path"] == "notes/keep.bin" for item in status_after_keep["not_synced"])
    after_keep = driver.cli("sync", "now", "--json")
    assert after_keep.exit_code == 0, after_keep.stdout + after_keep.stderr
    tree = run_git(["--git-dir", str(bare), "ls-tree", "-r", "--name-only", "main"], cwd=isolated_home)
    assert "notes/keep.bin" not in tree
    with _uds(sock) as http:
        tracked = http.post("/v1/sync/excluded/keep-local", json={"path": "notes/small.md"})
        assert tracked.status_code == 400, tracked.text
        assert tracked.json()["error_code"] == "sync_path_tracked"


@requires("sync.mvp", "ops.sqlite_migrations")
def test_sync_rounds_persist_in_runs_db_v5(driver, isolated_home: Path) -> None:
    import sqlite3

    bare = _bare(isolated_home)
    assert driver.cli("sync", "remote", "set", str(bare), "--json").exit_code == 0
    _write(driver.vault() / "notes" / "one.md", "one\n")
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr
    round_id = res.json()["round"]["id"]
    db_path = driver.vault().parent / "runs.db"
    with sqlite3.connect(db_path) as conn:
        assert conn.execute("SELECT COUNT(*) FROM sync_rounds").fetchone()[0] >= 1
        row = conn.execute(
            "SELECT status, trig, files_out FROM (SELECT status, \"trigger\" AS trig, files_out FROM sync_rounds WHERE id = ?)",
            (round_id,),
        ).fetchone()
        assert row is not None
        assert row[0] == "ok"
        assert row[1] == "manual"
        assert row[2] >= 1
        files = conn.execute(
            "SELECT path, direction, change FROM sync_round_files WHERE round_id = ? ORDER BY path",
            (round_id,),
        ).fetchall()
        assert ("notes/one.md", "out", "A") in files
