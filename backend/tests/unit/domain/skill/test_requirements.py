"""Parsing SKILL.md ``requires:`` leniently: what is understood is kept, the
rest is skipped; the retired commands list is ignored (spec skill-manager
"Declare the secrets a skill requires", "Declare the tools a skill requires")."""

from __future__ import annotations

import pytest

from coffer.domain.skill.requirements import (
    ToolRequirement,
    parse_requires,
    required_skills_from_skill_md,
    requirements_from_skill_md,
)

_SECRETS_DOC = """---
name: issues
description: Files issues.
requires:
  commands: [gh]
  secrets: [GITHUB_TOKEN, "bad name", GITHUB_TOKEN, npm.token]
---
"""


@pytest.mark.acceptance(
    spec="skill-manager", scenario="a skill's secrets are read from the mapping form"
)
def test_the_mapping_form_names_secrets_and_skips_what_is_not_a_name() -> None:
    parsed = requirements_from_skill_md(_SECRETS_DOC)
    assert parsed.secrets == ("GITHUB_TOKEN", "npm.token")
    assert parsed.declared is True


_TOOLS_DOC = """---
name: triage
description: Triage.
requires:
  commands: [gh]
  tools: [github, {name: billing-api, why: Reads invoices.}, "bad name", github]
metadata:
  requires: [coffer-evidence, coffer-evidence, "", 7]
---
"""


@pytest.mark.acceptance(
    spec="skill-manager", scenario="a skill's tools are read from the mapping form"
)
def test_the_mapping_form_names_tools_and_skips_what_is_not_a_name() -> None:
    parsed = requirements_from_skill_md(_TOOLS_DOC)
    assert parsed.tools == (
        ToolRequirement("github"),
        ToolRequirement("billing-api", "Reads invoices."),
    )


def test_metadata_requires_names_the_skills_a_skill_loads() -> None:
    assert required_skills_from_skill_md(_TOOLS_DOC) == ("coffer-evidence",)
    assert required_skills_from_skill_md("---\nname: a\ndescription: b\n---\n") == ()


@pytest.mark.acceptance(
    spec="skill-manager",
    scenario="a legacy commands list is a declaration and reads no secrets",
)
def test_the_retired_list_form_is_a_declaration_and_reads_nothing() -> None:
    parsed = parse_requires(["gh", {"secrets": ["GITHUB_TOKEN"]}])
    assert parsed.declared is True
    assert parsed.secrets == ()
    assert parsed.tools == ()


@pytest.mark.parametrize("junk", [7, {"a": 1}, [3], ["x/y"], [""]])
def test_a_secrets_value_that_is_not_names_declares_none(junk: object) -> None:
    parsed = parse_requires({"secrets": junk})
    assert parsed.secrets == ()


def test_a_single_secret_name_is_one_secret() -> None:
    assert parse_requires({"secrets": "API_KEY"}).secrets == ("API_KEY",)


def test_unknown_keys_under_the_mapping_are_ignored() -> None:
    parsed = parse_requires({"commands": ["jq"], "flags": ["rg"], "env": {"A": "b"}})
    assert parsed.secrets == ()
    assert parsed.tools == ()
    assert parsed.declared is True


@pytest.mark.parametrize(
    "text",
    [
        "no frontmatter at all\n",
        "",
        "---\nname: x\n",  # never closed
        "---\n: [unbalanced\n---\n",  # not YAML
        "---\n- a list\n---\n",  # not a mapping
        "---\nname: x\n---\n",  # no requires
    ],
)
def test_skill_md_without_a_readable_requires_declares_nothing(text: str) -> None:
    parsed = requirements_from_skill_md(text)
    assert parsed.declared is False
    assert parsed.secrets == ()
    assert parsed.tools == ()


@pytest.mark.acceptance(
    spec="skill-manager", scenario="a skill with no requires key has not declared"
)
def test_a_skill_with_no_requires_key_has_not_declared() -> None:
    parsed = requirements_from_skill_md("---\nname: s\n---\n")
    assert parsed.declared is False
    assert requirements_from_skill_md("no frontmatter").declared is False


@pytest.mark.acceptance(spec="skill-manager", scenario="an empty requires is a declaration")
@pytest.mark.parametrize("empty", ["[]", "{}"])
def test_an_explicit_empty_requires_is_declared(empty: str) -> None:
    parsed = requirements_from_skill_md(f"---\nname: s\nrequires: {empty}\n---\n")
    assert parsed.declared is True
    assert parsed.secrets == ()
    assert parsed.tools == ()
