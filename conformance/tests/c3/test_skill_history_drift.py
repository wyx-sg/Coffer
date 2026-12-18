"""C3: per-skill vault git history/rollback and delivery drift detection/repair."""

from __future__ import annotations

import json
from pathlib import Path

from capabilities import requires
from tests.helpers import run_git


def _skill(root: Path, name: str) -> Path:
    root.mkdir(parents=True, exist_ok=True)
    (root / "SKILL.md").write_text(
        f"---\nname: {name}\ndescription: {name} skill\n---\n\nv1\n"
    )
    return root


@requires("skill.history_rollback")
def test_skill_history_rollback_protects_dirty_and_other_paths(driver, isolated_home: Path) -> None:
    vault = driver.vault()
    skill_a = _skill(vault / "skills" / "skill-a", "skill-a")
    _skill(vault / "skills" / "skill-b", "skill-b")
    kb_dir = vault / "knowledge" / "demo"
    kb_dir.mkdir(parents=True)
    (kb_dir / "README.md").write_text("# Demo\n")
    (kb_dir / "page.md").write_text("# Page\noriginal\n")
    if getattr(driver, "name", "") == "v2":
        if not (vault / ".git").exists():
            run_git(["init", "-b", "main"], cwd=vault)
    else:
        assert driver.cli("vault", "init").exit_code == 0
    # Commit baseline through git directly for deterministic revisions.
    run_git(["add", "-A"], cwd=vault)
    run_git(["commit", "-m", "v1 skills"], cwd=vault)
    v1_commit = run_git(["rev-parse", "HEAD"], cwd=vault)

    (skill_a / "added.md").write_text("added in v2\n")
    (kb_dir / "page.md").write_text("# Page\nupdated later\n")
    run_git(["add", "-A"], cwd=vault)
    run_git(["commit", "-m", "v2 skill-a and kb"], cwd=vault)

    history = driver.cli("skill", "history", "skill-a", "--json")
    assert history.exit_code == 0, history.stderr
    hist = history.json()
    assert hist["name"] == "skill-a"
    assert hist["dirty"] is False
    assert len(hist["entries"]) == 2
    assert hist["entries"][1]["subject"] == "v1 skills"

    # Dirty worktree blocks rollback without --force.
    (skill_a / "dirty.md").write_text("uncommitted\n")
    dirty_hist = driver.cli("skill", "history", "skill-a", "--json").json()
    assert dirty_hist["dirty"] is True
    blocked = driver.cli("skill", "rollback", "skill-a", v1_commit, "--json")
    assert blocked.exit_code != 0
    assert "skill_worktree_dirty" in blocked.stderr + blocked.stdout

    # --force rolls back only skill-a, removing later files and keeping kb untouched.
    rolled = driver.cli("skill", "rollback", "skill-a", v1_commit, "--force", "--json")
    assert rolled.exit_code == 0, rolled.stderr
    result = rolled.json()
    assert result["changed"] is True
    assert result["short_rev"] == v1_commit[:7]
    assert not (skill_a / "added.md").exists()
    assert not (skill_a / "dirty.md").exists()
    assert (skill_a / "SKILL.md").read_text().endswith("v1\n")
    assert (kb_dir / "page.md").read_text() == "# Page\nupdated later\n"
    assert (vault / "skills" / "skill-b" / "SKILL.md").exists()

    # Rollback creates a forward commit; repeating is a no-op.
    log_subject = run_git(["log", "-1", "--format=%s"], cwd=vault)
    assert log_subject.startswith("revert(skill): rollback skill-a")
    noop = driver.cli("skill", "rollback", "skill-a", v1_commit, "--json")
    assert noop.exit_code == 0, noop.stderr
    assert noop.json()["changed"] is False

    # Invalid revisions and unrelated staged changes are rejected.
    bad_rev = driver.cli("skill", "rollback", "skill-a", "bad rev", "--json")
    assert bad_rev.exit_code != 0
    assert "invalid_revision" in bad_rev.stderr + bad_rev.stdout
    (kb_dir / "page.md").write_text("# Page\nstaged change\n")
    run_git(["add", "knowledge/demo/page.md"], cwd=vault)
    staged_block = driver.cli("skill", "rollback", "skill-a", v1_commit, "--json")
    assert staged_block.exit_code != 0
    assert "vault_index_dirty" in staged_block.stderr + staged_block.stdout


@requires("skill.drift")
def test_skill_drift_detects_and_repairs_safe_cases(driver, isolated_home: Path) -> None:
    # Install claude and codex hosts with hand-written skills.
    (isolated_home / ".claude").mkdir(parents=True, exist_ok=True)
    (isolated_home / ".codex").mkdir(parents=True, exist_ok=True)
    hand = isolated_home / ".codex" / "skills" / "user-hand"
    hand.mkdir(parents=True, exist_ok=True)
    (hand / "SKILL.md").write_text("---\nname: user-hand\ndescription: hand\n---\n")
    vault = driver.vault()
    skill = _skill(vault / "skills" / "drift-demo", "drift-demo")
    assert driver.cli("agents", "sync", "--json").exit_code == 0

    claude_skills = isolated_home / ".claude" / "skills"
    codex_legacy = isolated_home / ".codex" / "skills"
    link = claude_skills / "drift-demo"
    assert link.is_symlink()
    # Remove link -> missing_link.
    link.unlink()
    # Broken link.
    (claude_skills / "broken-skill").symlink_to(vault / "skills" / "nonexistent")
    # Orphan link pointing to deleted vault skill.
    (claude_skills / "deleted-skill").symlink_to(vault / "skills" / "deleted-skill")
    # Tampered link pointing outside vault.
    outside = isolated_home / "outside-dir"
    outside.mkdir()
    (claude_skills / "tampered-skill").symlink_to(outside)
    # Replaced with regular directory.
    replaced = claude_skills / "drift-replaced"
    replaced.mkdir()
    (replaced / "SKILL.md").write_text("---\nname: drift-replaced\ndescription: x\n---\n")
    _skill(vault / "skills" / "drift-replaced", "drift-replaced")
    # Legacy Codex symlink pointing into vault.
    (codex_legacy / "legacy-skill").symlink_to(skill)

    drift = driver.cli("skill", "drift", "--json")
    assert drift.exit_code == 0, drift.stderr
    kinds = {item["kind"] for item in drift.json()["items"]}
    assert {
        "missing_link",
        "broken_link",
        "orphan_link",
        "tampered_link",
        "replaced_with_regular",
        "legacy_codex_link",
    } <= kinds

    repaired = driver.cli("skill", "drift", "--repair", "--json")
    assert repaired.exit_code == 0, repaired.stderr
    payload = repaired.json()
    assert payload["repaired"] >= 3
    by_kind = {}
    for item in payload["items"]:
        by_kind.setdefault(item["kind"], []).append(item)
    # Safe cases repaired.
    assert (claude_skills / "drift-demo").is_symlink()
    assert not (claude_skills / "broken-skill").is_symlink()
    assert not (claude_skills / "broken-skill").exists()
    assert not (claude_skills / "deleted-skill").is_symlink()
    assert not (codex_legacy / "legacy-skill").is_symlink()
    assert (isolated_home / ".agents" / "skills" / "legacy-skill").is_symlink()
    # Blocked cases never overwritten.
    assert (claude_skills / "tampered-skill").is_symlink()
    assert (claude_skills / "tampered-skill").resolve() == outside.resolve()
    assert replaced.is_dir() and not replaced.is_symlink()
    assert any(item["blocked"] for item in payload["items"])
    # User hand-written dir preserved.
    assert (hand / "SKILL.md").is_file()
    # Re-running repair is idempotent apart from intentionally blocked items.
    again = driver.cli("skill", "drift", "--repair", "--json").json()
    assert again["repaired"] == 0, again
