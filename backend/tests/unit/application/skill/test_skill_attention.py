"""SkillAttentionSource: a skill's declared secrets that are not set raise one
needs-you item opening the Secrets page, and a set secret clears it."""

from __future__ import annotations

from collections.abc import Sequence

import pytest

from coffer.application.skill.attention import SkillAttentionSource
from coffer.application.skill.documents import SkillDocument


def _secret_md(name: str, secrets: str) -> str:
    return f"---\nname: {name}\ndescription: d\nrequires:\n  secrets: [{secrets}]\n---\n"


class _Skills:
    def __init__(self, docs: dict[str, str]) -> None:
        self.docs = docs

    async def skill_documents(self) -> Sequence[SkillDocument]:
        return [SkillDocument(uid=f"uid-{n}", name=n, text=t) for n, t in self.docs.items()]


@pytest.mark.acceptance(
    spec="skill-manager",
    scenario="a secret a skill requires that is not set raises a needs-you item",
)
async def test_a_skill_missing_a_secret_raises_one_item_opening_secrets() -> None:
    stored = {"NPM_TOKEN"}
    asked: list[str] = []

    def secret_set(name: str) -> bool:
        asked.append(name)
        return name in stored

    source = SkillAttentionSource(
        skills=_Skills(
            {
                "triage": _secret_md("triage", "GH_TOKEN, NPM_TOKEN, SLACK_TOKEN"),
                "publish": _secret_md("publish", "NPM_TOKEN"),
            }
        ),
        secret_set=secret_set,
    )
    [item] = await source.items()
    assert (item.kind, item.uid, item.title, item.reason_code) == (
        "skill",
        "uid-triage",
        "triage",
        "skill_missing_secret",
    )
    assert item.reason == (
        "secret GH_TOKEN is not set; secret SLACK_TOKEN is not set; the skill requires them."
    )
    assert (item.action.verb, item.action.method, item.action.path) == (
        "set_secret",
        "POST",
        "/api/v1/secrets",
    )
    assert item.action.body == {"ref": "secret/GH_TOKEN"}
    # A person's task: no hand-off prompt.
    assert item.handoff is None
    assert set(asked) == {"GH_TOKEN", "NPM_TOKEN", "SLACK_TOKEN"}


async def test_a_secret_once_set_clears_its_item() -> None:
    stored: set[str] = set()
    source = SkillAttentionSource(
        skills=_Skills({"s": _secret_md("s", "API_KEY")}),
        secret_set=stored.__contains__,
    )
    [item] = await source.items()
    assert item.reason == "secret API_KEY is not set; the skill requires it."
    stored.add("API_KEY")
    assert await source.items() == []
