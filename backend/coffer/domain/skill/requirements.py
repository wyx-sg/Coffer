"""What a skill's SKILL.md ``requires:`` declares: the Coffer secrets and the
MCP servers / custom-tool groups it needs.

```yaml
requires:
  secrets: [GITHUB_TOKEN]       # names in Coffer's secret store; never values
  tools: [github, {name: billing-api, why: Reads invoices.}]
```

A skill written for an older Coffer may still carry the retired commands list
(``requires: [gh]``, ``requires: {commands: [gh]}``): it is accepted as a
declaration and its commands are ignored — Coffer no longer inventories
command-line tools (OpenSpec change ``remove-scheduled-tasks-and-clis``).

``metadata.requires`` is a different thing — the other skills this one loads —
read by :func:`required_skills_from_skill_md`.

Parsed leniently: the frontmatter is third-party, like ``allowed-tools``, so
an entry that is not understood is skipped, never a reason to refuse the skill.
"""

from __future__ import annotations

import re
from dataclasses import dataclass

from coffer.domain.secrets import is_valid_secret_name
from coffer.domain.skill.validator import parse_frontmatter

_TEXT_MAX = 200
#: A resource name as Coffer files MCP servers and tool groups under.
_TOOL_NAME_RE = re.compile(r"^[A-Za-z0-9_.\-]{1,64}$")


@dataclass(frozen=True)
class ToolRequirement:
    """One MCP server or custom-tool group a skill calls, by its Coffer name."""

    name: str
    why: str | None = None


@dataclass(frozen=True)
class RequirementsParse:
    #: The Coffer secret names the skill needs, in the order declared.
    secrets: tuple[str, ...] = ()
    #: The MCP servers and custom-tool groups the skill calls, in declared order.
    tools: tuple[ToolRequirement, ...] = ()
    #: A ``requires:`` key was written (even an empty ``[]`` / ``{}``): the
    #: skill said what it needs. False is "did not say", which is not "needs
    #: nothing" (spec skill-manager "Tell a skill that declares nothing from
    #: one that has not declared").
    declared: bool = False


def requirements_from_skill_md(text: str) -> RequirementsParse:
    """The ``requires:`` declarations of a SKILL.md document; empty when there is none."""
    data = parse_frontmatter(text)
    if data is None or "requires" not in data:
        return RequirementsParse()
    return parse_requires(data["requires"])


def parse_requires(value: object) -> RequirementsParse:
    """Every secret and tool of a ``requires:`` value that can be used. A name
    declared twice keeps its first entry; the list form and a legacy
    ``commands`` key are accepted as a declaration and read nothing."""
    if not isinstance(value, dict):
        return RequirementsParse(declared=True)
    secrets = _secrets(value.get("secrets"))
    tools = _tools(value.get("tools"))
    return RequirementsParse(secrets, tools, declared=True)


def _secrets(value: object) -> tuple[str, ...]:
    """The ``secrets:`` list of the mapping form: secret names, never values."""
    if isinstance(value, str):
        value = [value]
    if value is None or not isinstance(value, list):
        return ()
    out: list[str] = []
    for entry in value:
        name = entry.strip() if isinstance(entry, str) else None
        if not name or not is_valid_secret_name(name) or name in out:
            continue
        out.append(name)
    return tuple(out)


def _tools(value: object) -> tuple[ToolRequirement, ...]:
    """The ``tools:`` list of the mapping form: names, each optionally with a why."""
    if isinstance(value, str):
        value = [value]
    if value is None or not isinstance(value, list):
        return ()
    out: list[ToolRequirement] = []
    for entry in value:
        why: str | None = None
        if isinstance(entry, dict):
            why = _text(entry.get("why"))
            entry = entry.get("name")
        name = entry.strip() if isinstance(entry, str) else None
        if not name or not _TOOL_NAME_RE.match(name) or any(t.name == name for t in out):
            continue
        out.append(ToolRequirement(name, why))
    return tuple(out)


def required_skills_from_skill_md(text: str) -> tuple[str, ...]:
    """The skills a SKILL.md says it loads (``metadata.requires``: a list of
    skill names), in declared order; empty when there are none or it is not a list."""
    data = parse_frontmatter(text)
    metadata = data.get("metadata") if data else None
    value = metadata.get("requires") if isinstance(metadata, dict) else None
    if isinstance(value, str):
        value = [value]
    if not isinstance(value, list):
        return ()
    names = [v.strip() for v in value if isinstance(v, str) and v.strip()]
    return tuple(dict.fromkeys(names))


def _text(value: object) -> str | None:
    if not isinstance(value, str):
        return None
    text = " ".join(value.split())
    if not text:
        return None
    return text[:_TEXT_MAX]


__all__ = [
    "RequirementsParse",
    "ToolRequirement",
    "parse_requires",
    "required_skills_from_skill_md",
    "requirements_from_skill_md",
]
