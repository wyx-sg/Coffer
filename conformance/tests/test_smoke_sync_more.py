"""Multi-machine sync: inbound deletion breaker (keep/apply), edit-vs-delete, large files."""

from __future__ import annotations

from pathlib import Path

from capabilities import requires
from tests.helpers import run_git


def _write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


def _bare(isolated_home: Path) -> Path:
    bare = isolated_home / "remote.git"
    run_git(["init", "--bare", str(bare)], cwd=isolated_home)
    return bare


def _start_pair(driver, isolated_home: Path, home_factory, driver_factory, fake_agents, files: dict[str, str]):
    bare = _bare(isolated_home)
    res = driver.cli("sync", "remote", "set", str(bare), "--json")
    assert res.exit_code == 0, res.stderr
    for rel, content in files.items():
        _write(driver.vault() / rel, content)
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr
    second_home = home_factory()
    second_cm = driver_factory.start(second_home, extra_env=fake_agents.env_vars)
    second = second_cm.__enter__()
    joined = second.cli("sync", "join", str(bare), "--json")
    assert joined.exit_code == 0, joined.stderr
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr
    res = second.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr
    return bare, second, second_cm


@requires("sync.mvp")
def test_sync_inbound_deletion_breaker_keep_and_apply(
    driver, isolated_home: Path, home_factory, driver_factory, fake_agents
) -> None:
    files = {"knowledge/many/README.md": "# Many\n"}
    for index in range(25):
        files[f"knowledge/many/doc-{index:02d}.md"] = f"# Doc {index}\n"
    _bare_path, second, second_cm = _start_pair(
        driver, isolated_home, home_factory, driver_factory, fake_agents, files
    )
    try:
        docs = driver.vault() / "knowledge" / "many"
        for index in range(21):
            (docs / f"doc-{index:02d}.md").unlink()
        res = driver.cli("sync", "now", "--json")
        assert res.exit_code == 0, res.stderr
        status = driver.cli("sync", "status", "--json").json()
        hold = next(item for item in status["needs_you"] if item["kind"] == "outbound_deletion_hold")
        applied = driver.cli("sync", "hold", hold["id"], "--apply", "--json")
        assert applied.exit_code == 0, applied.stderr
        tree = run_git(["--git-dir", str(_bare_path), "ls-tree", "-r", "--name-only", "main"], cwd=isolated_home)
        assert "knowledge/many/doc-00.md" not in tree

        # Second Mac pulls the mass deletion: the whole round is held.
        second_now = second.cli("sync", "now", "--json")
        assert second_now.exit_code == 0, second_now.stderr
        second_data = second_now.json()
        assert second_data["round"]["status"] == "held"
        second_status = second_data["status"]
        inbound = next(item for item in second_status["needs_you"] if item["kind"] == "inbound_deletion_hold")
        second_docs = second.vault() / "knowledge" / "many"
        assert (second_docs / "doc-00.md").exists()

        # Keep files here: local docs are re-uploaded and restored on the remote.
        kept = second.cli("sync", "hold", inbound["id"], "--restore", "--json")
        assert kept.exit_code == 0, kept.stderr
        assert (second_docs / "doc-00.md").exists()
        tree = run_git(["--git-dir", str(_bare_path), "ls-tree", "-r", "--name-only", "main"], cwd=isolated_home)
        assert "knowledge/many/doc-00.md" in tree
        first_now = driver.cli("sync", "now", "--json")
        assert first_now.exit_code == 0, first_now.stderr
        assert (docs / "doc-00.md").exists()

        # Delete again, apply on the second Mac, and confirm the deletion propagates.
        for index in range(21):
            (docs / f"doc-{index:02d}.md").unlink()
        driver.cli("sync", "now", "--json")
        status = driver.cli("sync", "status", "--json").json()
        hold = next(item for item in status["needs_you"] if item["kind"] == "outbound_deletion_hold")
        driver.cli("sync", "hold", hold["id"], "--apply", "--json")
        second_now = second.cli("sync", "now", "--json")
        assert second_now.exit_code == 0, second_now.stderr
        config = second_now.json()
        assert config["round"]["status"] == "held"
        inbound = next(item for item in config["status"]["needs_you"] if item["kind"] == "inbound_deletion_hold")
        applied = second.cli("sync", "hold", inbound["id"], "--apply", "--json")
        assert applied.exit_code == 0, applied.stderr
        assert not (second_docs / "doc-00.md").exists()
        tree = run_git(["--git-dir", str(_bare_path), "ls-tree", "-r", "--name-only", "main"], cwd=isolated_home)
        assert "knowledge/many/doc-00.md" not in tree
    finally:
        second_cm.__exit__(None, None, None)


@requires("sync.mvp")
def test_sync_edit_vs_delete_keeps_modified_version(
    driver, isolated_home: Path, home_factory, driver_factory, fake_agents
) -> None:
    bare, second, second_cm = _start_pair(
        driver,
        isolated_home,
        home_factory,
        driver_factory,
        fake_agents,
        {"knowledge/team/README.md": "# Team\n", "knowledge/team/doc.md": "base\n"},
    )
    try:
        (driver.vault() / "knowledge" / "team" / "doc.md").unlink()
        res = driver.cli("sync", "now", "--json")
        assert res.exit_code == 0, res.stderr
        second_doc = second.vault() / "knowledge" / "team" / "doc.md"
        _write(second_doc, "modified on second\n")
        res = second.cli("sync", "now", "--json")
        assert res.exit_code == 0, res.stderr
        data = res.json()
        assert data["round"]["conflicts_new"] == 1
        assert second_doc.read_text() == "modified on second\n"
        conflict = next(item for item in data["status"]["needs_you"] if item["kind"] == "conflict")
        sock = second.vault().parent / "run" / "daemon.sock"
        import httpx

        with httpx.Client(transport=httpx.HTTPTransport(uds=str(sock)), base_url="http://localhost", timeout=15.0) as http:
            detail = http.get(f"/v1/sync/conflicts/{conflict['id']}")
            assert detail.status_code == 200
            assert detail.json()["conflict"]["kind"] == "edit_vs_delete"
        kept = second.cli("sync", "resolve", conflict["id"], "--keep", "--json")
        assert kept.exit_code == 0, kept.stderr
        second.cli("sync", "now", "--json")
        driver.cli("sync", "now", "--json")
        assert (driver.vault() / "knowledge" / "team" / "doc.md").read_text() == "modified on second\n"
    finally:
        second_cm.__exit__(None, None, None)


@requires("sync.mvp")
def test_sync_large_file_skipped_and_remote_url_credentials_rejected(
    driver, isolated_home: Path
) -> None:
    bare = _bare(isolated_home)
    rejected = driver.cli("sync", "remote", "check", "https://user:token@github.com/me/vault.git", "--json")
    assert rejected.exit_code == 1
    assert "invalid_remote_url" in rejected.stderr

    res = driver.cli("sync", "remote", "set", str(bare), "--json")
    assert res.exit_code == 0, res.stderr
    big = driver.vault() / "notes" / "big.bin"
    big.parent.mkdir(parents=True, exist_ok=True)
    big.write_bytes(b"x" * (10 * 1024 * 1024 + 1))
    _write(driver.vault() / "notes" / "small.md", "small\n")
    res = driver.cli("sync", "now", "--json")
    assert res.exit_code == 0, res.stderr
    status = driver.cli("sync", "status", "--json").json()
    assert any(item["path"] == "notes/big.bin" for item in status["not_synced"])
    tree = run_git(["--git-dir", str(bare), "ls-tree", "-r", "--name-only", "main"], cwd=isolated_home)
    assert "notes/big.bin" not in tree
    assert "notes/small.md" in tree


@requires("sync.mvp")
def test_sync_structured_toml_merge_combines_distinct_entries(
    driver, isolated_home: Path, home_factory, driver_factory, fake_agents
) -> None:
    import tomllib

    base_mcp = (
        "# shared header\n"
        "[[server]]\n"
        'name = "shared"\n'
        'transport = "http"\n'
        'url = "https://base.invalid/mcp"\n'
        'enabled = true\n'
    )
    base_providers = (
        "[[provider]]\n"
        'name = "base"\n'
        'kind = "anthropic"\n'
        'base_url = "https://base.invalid"\n'
        'secret = "secret://base"\n'
    )
    base_skills = '[[skill]]\nname = "base"\nenabled = true\n'
    bare, second, second_cm = _start_pair(
        driver,
        isolated_home,
        home_factory,
        driver_factory,
        fake_agents,
        {
            "mcp.toml": base_mcp,
            "providers.toml": base_providers,
            "skills.toml": base_skills,
        },
    )
    try:
        mac2_mcp = second.vault() / "mcp.toml"
        mac2_providers = second.vault() / "providers.toml"
        mac2_skills = second.vault() / "skills.toml"
        mac1_mcp = driver.vault() / "mcp.toml"
        mac1_providers = driver.vault() / "providers.toml"
        mac1_skills = driver.vault() / "skills.toml"

        # First Mac (driver) adds "alpha" entries; second Mac adds "beta" entries.
        _write(
            mac1_mcp,
            base_mcp
            + '\n[[server]]\nname = "alpha"\ntransport = "http"\nurl = "https://alpha.invalid/mcp"\n',
        )
        _write(
            mac1_providers,
            base_providers
            + '\n[[provider]]\nname = "alpha"\nkind = "openai"\nbase_url = "https://alpha.invalid"\nsecret = "secret://alpha"\n',
        )
        _write(
            mac1_skills,
            base_skills + '\n[[skill]]\nname = "alpha"\nenabled = true\n',
        )
        assert driver.cli("sync", "now", "--json").exit_code == 0

        _write(
            mac2_mcp,
            base_mcp
            + '\n# local comment\n[[server]]\nname = "beta"\ntransport = "http"\nurl = "https://beta.invalid/mcp"\n',
        )
        _write(
            mac2_providers,
            base_providers
            + '\n[[provider]]\nname = "beta"\nkind = "gemini"\nbase_url = "https://beta.invalid"\nsecret = "secret://beta"\n',
        )
        _write(
            mac2_skills,
            base_skills + '\n[[skill]]\nname = "beta"\nenabled = false\n',
        )
        merged = second.cli("sync", "now", "--json")
        assert merged.exit_code == 0, merged.stderr
        data = merged.json()
        assert data["round"]["conflicts_new"] == 0
        assert data["status"]["conflicts_count"] == 0
        assert not list(second.vault().glob(".coffer/conflicts/*.toml"))

        for path in (mac2_mcp, mac2_providers, mac2_skills):
            assert path.read_text().count("alpha") >= 1
            assert path.read_text().count("beta") >= 1
        assert "# local comment" in mac2_mcp.read_text()
        servers = tomllib.loads(mac2_mcp.read_text())["server"]
        assert {entry["name"] for entry in servers} == {"shared", "alpha", "beta"}
        providers = tomllib.loads(mac2_providers.read_text())["provider"]
        assert {entry["name"] for entry in providers} == {"base", "alpha", "beta"}
        skills = tomllib.loads(mac2_skills.read_text())["skill"]
        assert {entry["name"] for entry in skills} == {"base", "alpha", "beta"}

        # First Mac receives the merged tree without conflicts as well.
        pulled = driver.cli("sync", "now", "--json")
        assert pulled.exit_code == 0, pulled.stderr
        assert pulled.json()["round"]["conflicts_new"] == 0
        assert {entry["name"] for entry in tomllib.loads(mac1_mcp.read_text())["server"]} == {
            "shared",
            "alpha",
            "beta",
        }
        tree = run_git(["--git-dir", str(bare), "ls-tree", "-r", "--name-only", "main"], cwd=isolated_home)
        assert ".coffer/conflicts" not in tree
    finally:
        second_cm.__exit__(None, None, None)


@requires("sync.mvp")
def test_sync_toml_same_key_and_edit_delete_conflicts_fall_back(
    driver, isolated_home: Path, home_factory, driver_factory, fake_agents
) -> None:
    import tomllib

    base_mcp = (
        '[[server]]\nname = "shared"\ntransport = "http"\n'
        'url = "https://base.invalid/mcp"\n'
        '[[server]]\nname = "other"\ntransport = "http"\n'
        'url = "https://other.invalid/mcp"\n'
    )
    bare, second, second_cm = _start_pair(
        driver,
        isolated_home,
        home_factory,
        driver_factory,
        fake_agents,
        {"mcp.toml": base_mcp},
    )
    try:
        mac2_mcp = second.vault() / "mcp.toml"
        mac1_mcp = driver.vault() / "mcp.toml"

        _write(mac1_mcp, base_mcp.replace("https://base.invalid/mcp", "https://first.invalid/mcp"))
        assert driver.cli("sync", "now", "--json").exit_code == 0
        _write(mac2_mcp, base_mcp.replace("https://base.invalid/mcp", "https://second.invalid/mcp"))
        conflict = second.cli("sync", "now", "--json")
        assert conflict.exit_code == 0, conflict.stderr
        data = conflict.json()
        assert data["round"]["conflicts_new"] == 1
        assert data["status"]["conflicts_count"] == 1
        record = next(
            item for item in data["status"]["needs_you"] if item["kind"] == "conflict"
        )
        parsed = tomllib.loads(mac2_mcp.read_text())
        urls = {entry["name"]: entry["url"] for entry in parsed["server"]}
        assert urls["shared"] in {"https://first.invalid/mcp", "https://second.invalid/mcp"}
        docs = [
            path
            for path in second.vault().glob(".coffer/conflicts/*.toml")
            if 'path = "mcp.toml"' in path.read_text()
        ]
        assert len(docs) == 1
        # Resolve the conflict so the pair stays clean for the edit/delete scenario.
        resolved = second.cli("sync", "resolve", record["id"], "--keep", "--json")
        assert resolved.exit_code == 0, resolved.stderr
        assert driver.cli("sync", "now", "--json").exit_code == 0
        assert second.cli("sync", "now", "--json").exit_code == 0

        # First Mac deletes "shared"; second Mac modifies "shared".
        deleted = (
            '[[server]]\nname = "other"\ntransport = "http"\n'
            'url = "https://other.invalid/mcp"\n'
        )
        _write(mac1_mcp, deleted)
        assert driver.cli("sync", "now", "--json").exit_code == 0
        _write(mac2_mcp, base_mcp.replace("https://base.invalid/mcp", "https://edited.invalid/mcp"))
        edit_delete = second.cli("sync", "now", "--json")
        assert edit_delete.exit_code == 0, edit_delete.stderr
        data = edit_delete.json()
        assert data["round"]["conflicts_new"] >= 1
        assert data["status"]["conflicts_count"] >= 1
        parsed = tomllib.loads(mac2_mcp.read_text())
        assert {entry["name"] for entry in parsed["server"]} <= {"shared", "other"}
        docs = [
            path
            for path in second.vault().glob(".coffer/conflicts/*.toml")
            if 'path = "mcp.toml"' in path.read_text()
        ]
        assert len(docs) >= 1
    finally:
        second_cm.__exit__(None, None, None)
