"""Smoke: shared skills listing and non-invasive host delivery."""

from __future__ import annotations

from pathlib import Path

from capabilities import requires


@requires("core.skills_list")
def test_skill_list_and_agents_sync_non_invasive(driver, isolated_home: Path) -> None:
    vault = driver.vault()
    skill_dir = vault / "skills" / "demo-skill"
    skill_dir.mkdir(parents=True, exist_ok=True)
    (skill_dir / "SKILL.md").write_text(
        "---\n"
        "name: demo-skill\n"
        "description: Demo skill for conformance\n"
        "---\n\n"
        "# Demo\n"
    )

    listed = driver.cli("skill", "list", "--json")
    assert listed.exit_code == 0, listed.stderr
    names = [
        item["name"] if isinstance(item, dict) else item
        for item in listed.json()["skills"]
    ]
    assert "demo-skill" in names

    claude_dir = isolated_home / ".claude"
    hand_written = claude_dir / "skills" / "hand-written"
    hand_written.mkdir(parents=True, exist_ok=True)
    hand_content = "# hand written by the user\n"
    (hand_written / "SKILL.md").write_text(hand_content)

    synced = driver.cli("agents", "sync", "--json")
    assert synced.exit_code == 0, synced.stderr
    payload = synced.json()
    assert "agents" in payload

    delivered = claude_dir / "skills" / "demo-skill"
    assert delivered.exists()
    assert (delivered / "SKILL.md").is_file()
    assert delivered.resolve() == skill_dir.resolve() or (
        delivered.resolve() / "SKILL.md"
    ).samefile(skill_dir / "SKILL.md")
    assert (hand_written / "SKILL.md").read_text() == hand_content
    assert "hand-written" == hand_written.name
