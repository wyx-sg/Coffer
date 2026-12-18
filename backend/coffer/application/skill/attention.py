"""What a skill needs a person for, on the Overview's "needs you" list.

A managed skill that declares a Coffer secret the secret store does not hold
raises one item per skill (kind ``skill``, reason code
``skill_missing_secret``) naming every such secret, with the Secrets page's own
write as its action and no hand-off — setting a secret is the person's task
(spec skill-manager "Report a secret a skill requires that is not set"). The
secret presence is checked afresh on every read, asking only whether each name
is in the store (never a value)."""

from __future__ import annotations

import asyncio
from collections.abc import Callable, Sequence
from dataclasses import dataclass

from coffer.application.attention import AttentionAction, AttentionItem, Severity
from coffer.application.skill.documents import SkillDocumentsPort
from coffer.domain.secrets import secret_ref
from coffer.domain.skill.requirements import requirements_from_skill_md


@dataclass(frozen=True)
class MissingSecret:
    """A secret a managed skill declares that is not in the secret store."""

    skill_uid: str
    skill_name: str
    secret: str


class SkillAttentionSource:
    name = "skill"
    feature: str | None = None

    def __init__(self, *, skills: SkillDocumentsPort, secret_set: Callable[[str], bool]) -> None:
        self._skills = skills
        self._secret_set = secret_set

    async def items(self) -> Sequence[AttentionItem]:
        return _secret_items(await self._missing_secrets())

    async def _missing_secrets(self) -> tuple[MissingSecret, ...]:
        out: list[MissingSecret] = []
        for doc in await self._skills.skill_documents():
            if doc.text is None:
                continue
            for name in requirements_from_skill_md(doc.text).secrets:
                if not await asyncio.to_thread(self._secret_set, name):
                    out.append(MissingSecret(doc.uid, doc.name, name))
        return tuple(out)


def _secret_items(missing: Sequence[MissingSecret]) -> list[AttentionItem]:
    """One item per skill (the list keys an item by kind, uid and reason),
    naming every secret of it that is not set."""
    by_skill: dict[str, list[MissingSecret]] = {}
    for m in missing:
        by_skill.setdefault(m.skill_uid, []).append(m)
    return [_secret_item(group) for group in by_skill.values()]


def _secret_item(group: Sequence[MissingSecret]) -> AttentionItem:
    first = group[0]
    unset = "; ".join(f"secret {m.secret} is not set" for m in group)
    return AttentionItem(
        kind="skill",
        uid=first.skill_uid,
        title=first.skill_name,
        reason_code="skill_missing_secret",
        reason=f"{unset}; the skill requires {'it' if len(group) == 1 else 'them'}.",
        severity=Severity.WARNING,
        # The Secrets page's own write, with the ref and no value: the person
        # supplies the secret there.
        action=AttentionAction(
            verb="set_secret",
            method="POST",
            path="/api/v1/secrets",
            body={"ref": secret_ref(first.secret)},
        ),
    )


__all__ = ["MissingSecret", "SkillAttentionSource"]
