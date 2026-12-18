"""The agent capability manifest — one descriptor record per supported agent.

This table is the single source of truth for per-agent behaviour that used to be
scattered across ``switch on AgentType`` sites (``types.py``, ``config_files``,
the MCP services, auto-detect). Adding an agent is adding one
:class:`AgentDescriptor` record; the consumers read the table.

To keep the import graph acyclic, ``types.py`` and ``config_files.py`` define the
low-level primitives (the ``AgentType`` enum, the ``ConfigFileSpec`` dataclass)
and read this table back via a *lazy* import inside their functions — this module
imports them at top level, they import this module only on demand.

:class:`AgentDescriptor` carries every per-type *value* Coffer needs: identity,
the program it runs as, the config-file allowlist, MCP injection, the skill
directory, and the MCP entries it keeps.
It also names the three *mechanism* facets — ``projection``, ``driver``,
``dependency_probe``
(``facets.py``) — which are ``None`` in this pure table and bound to their
implementations at the composition root (ADR
agent-mechanisms-are-optional-facets-on-the-descriptor).
"""

from __future__ import annotations

import pathlib
from collections.abc import Callable
from dataclasses import dataclass
from typing import TYPE_CHECKING, Any

from coffer.domain.agent.allowlists import (
    _antigravity_files,
    _claude_code_files,
    _codex_files,
    _home,
    _opencode_files,
)
from coffer.domain.agent.config_files import ConfigFileFormat, ConfigFileSpec
from coffer.domain.agent.mcp_injection import McpEntryStyle, McpInjectionSpec
from coffer.domain.agent.types import AgentType
from coffer.domain.channel_turn import TURN_TOKEN_ENV

if TYPE_CHECKING:
    from coffer.application.chat.ports import AgentDriver
    from coffer.domain.agent.facets import AgentProjection, DependencyProbe


@dataclass(frozen=True)
class AgentDescriptor:
    """Everything Coffer needs to know to manage one agent product."""

    type: AgentType
    display_name: str
    #: Standard config directory, relative to ``$HOME`` (e.g. ``.claude``,
    #: ``.codex``). Resolved against the live home at call time.
    config_subpath: str
    #: Builds the curated config-file allowlist, resolved against the agent's
    #: effective config dir.
    config_files: Callable[[pathlib.Path], tuple[ConfigFileSpec, ...]]
    #: How Coffer installs its own ``coffer`` MCP entry (None = MCP not managed).
    mcp: McpInjectionSpec | None = None
    #: Allowlist keys of files scanned when listing the agent's *own* MCP
    #: entries (spec agent-registry "List the MCP entries in the agent's own
    #: config files"). Defaults to the MCP injection file when unset.
    mcp_source_keys: tuple[str, ...] = ()
    #: Subpath of the skills-delivery directory under the config dir
    #: (``skills``). Coffer delivers a managed skill by symlinking (copy
    #: fallback) the master folder into it.
    skill_subpath: str = "skills"
    #: Where the agent reads personal skills from when that is under ``$HOME``
    #: rather than under its config dir (Codex: ``.agents/skills``). When set,
    #: Coffer delivers there, and ``<config_dir>/<skill_subpath>`` is the
    #: agent's older location, still scanned for skills it holds (ADR
    #: codex-skills-go-to-agents-skills).
    skill_home_subpath: str | None = None
    #: Other skills directories, relative to ``$HOME``, the agent also reads on
    #: its own (OpenCode reads ``~/.claude/skills``). Coffer never
    #: delivers there for this agent; the list only lets the reach panel say
    #: which agents see a skill delivered to another agent's directory.
    skill_also_reads: tuple[str, ...] = ()
    #: The environment variable the agent's own runtime reads a non-default
    #: config directory from (``CLAUDE_CONFIG_DIR``, ``CODEX_HOME``). Every
    #: process Coffer spawns to run the agent carries it for a custom
    #: ``config_dir`` — see :func:`coffer.domain.agent.home_env.home_env`.
    home_env_var: str = ""
    #: Allowlist keys of the agent's own files that carry hooks, used only by
    #: the one-time cleanup of Coffer's retired memory hook.
    hook_source_keys: tuple[str, ...] = ()
    #: The executable the agent runs as (``claude``, ``codex``) — what the
    #: dependency probe looks for on the agent's ``PATH``.
    program: str = ""
    #: The desktop app bundle the product also ships as (``Antigravity.app``),
    #: found where the operating system keeps applications when ``program``
    #: is not on the agent's ``PATH``. Empty when the product is its program.
    app_bundle: str = ""
    #: The product's official install page — where the Overview's first-run
    #: card sends a person whose machine does not have the program.
    install_url: str = ""
    #: Whether a connection's curated model list, once projected, REPLACES the
    #: list the agent's own login offers (Codex's ``model/list`` reads the
    #: catalogue pointer Coffer writes into ``config.toml``). Then the built-in
    #: models cannot be read while such a connection is active.
    curated_list_replaces_builtin: bool = False

    # --- mechanism facets (bound at the composition root; None here) ----------
    #: What Coffer can place into the agent, keyed by asset type x landing.
    projection: AgentProjection | None = None
    #: How Coffer runs a turn on the agent.
    driver: AgentDriver[Any] | None = None
    #: Whether the agent's program is installed here, and which version.
    dependency_probe: DependencyProbe | None = None

    def default_config_dir(self) -> pathlib.Path:
        return _home() / self.config_subpath

    def default_skill_dir(self) -> pathlib.Path:
        if self.skill_home_subpath is not None:
            return _home() / self.skill_home_subpath
        return self.default_config_dir() / self.skill_subpath

    def skill_dirs_read(self) -> tuple[pathlib.Path, ...]:
        """Every skills directory the agent reads at its standard location:
        the one Coffer delivers to, then the ones it also reads on its own."""
        return (self.default_skill_dir(), *(_home() / p for p in self.skill_also_reads))

    def skill_dir_for(self, config_dir: pathlib.Path) -> pathlib.Path:
        """Where skills are delivered for an agent whose config dir is ``config_dir``."""
        if self.skill_home_subpath is not None:
            return _home() / self.skill_home_subpath
        return config_dir / self.skill_subpath

    def resolved_mcp_source_keys(self) -> tuple[str, ...]:
        if self.mcp_source_keys:
            return self.mcp_source_keys
        return (self.mcp.config_key,) if self.mcp else ()


# --- the manifest --------------------------------------------------------------

AGENT_DESCRIPTORS: dict[AgentType, AgentDescriptor] = {
    AgentType.CLAUDE_CODE: AgentDescriptor(
        type=AgentType.CLAUDE_CODE,
        display_name="Claude Code",
        config_subpath=".claude",
        config_files=_claude_code_files,
        home_env_var="CLAUDE_CONFIG_DIR",
        program="claude",
        install_url="https://docs.claude.com/en/docs/claude-code/setup",
        hook_source_keys=("settings", "settings_local"),
        mcp=McpInjectionSpec(
            config_key="global",
            container_key="mcpServers",
            format=ConfigFileFormat.JSON,
            entry_style=McpEntryStyle.COMMAND_MAP,
        ),
        mcp_source_keys=("global", "settings"),
    ),
    AgentType.CODEX: AgentDescriptor(
        type=AgentType.CODEX,
        display_name="OpenAI Codex",
        config_subpath=".codex",
        config_files=_codex_files,
        home_env_var="CODEX_HOME",
        program="codex",
        install_url="https://developers.openai.com/codex/cli",
        curated_list_replaces_builtin=True,
        # Codex reads personal skills from ~/.agents/skills; its own
        # $CODEX_HOME/skills is kept only for backward compatibility.
        skill_home_subpath=".agents/skills",
        hook_source_keys=("hooks",),
        mcp=McpInjectionSpec(
            config_key="config",
            container_key="mcp_servers",
            format=ConfigFileFormat.TOML,
            entry_style=McpEntryStyle.COMMAND_MAP,
            # Codex hands an MCP server only a default environment and cuts a
            # tool call off after 60 s: pass the turn token through and let a
            # long tool call run.
            entry_extras=(
                ("env_vars", (TURN_TOKEN_ENV,)),
                ("tool_timeout_sec", 24 * 60 * 60),
            ),
        ),
        mcp_source_keys=("config",),
    ),
    AgentType.ANTIGRAVITY: AgentDescriptor(
        type=AgentType.ANTIGRAVITY,
        display_name="Antigravity",
        # The personal config layer the Antigravity App, CLI and IDE share;
        # each surface keeps its own data beside it (ADR
        # antigravity-joins-at-its-config-layer-only).
        config_subpath=".gemini/config",
        config_files=_antigravity_files,
        program="agy",
        # Most people run the desktop App without the agy CLI.
        app_bundle="Antigravity.app",
        install_url="https://antigravity.google/docs/install",
        mcp=McpInjectionSpec(
            config_key="mcp",
            container_key="mcpServers",
            format=ConfigFileFormat.JSON,
            entry_style=McpEntryStyle.COMMAND_MAP,
            # Antigravity cuts a tool call off after 180 s; a Coffer tool can
            # wait on the person (an approval) for longer.
            entry_extras=(("timeoutSeconds", 24 * 60 * 60),),
        ),
    ),
    AgentType.OPENCODE: AgentDescriptor(
        type=AgentType.OPENCODE,
        display_name="OpenCode",
        config_subpath=".config/opencode",
        config_files=_opencode_files,
        home_env_var="OPENCODE_CONFIG_DIR",
        program="opencode",
        install_url="https://opencode.ai/docs",
        skill_home_subpath=".agents/skills",
        # It also loads Claude Code's folder (opencode.ai docs/skills).
        skill_also_reads=(".claude/skills",),
        mcp=McpInjectionSpec(
            config_key="config",
            # The 1.x shape (servers directly under `mcp`), which 2.x still
            # loads; a 2.x file's `mcp.servers` is listed beside it.
            container_key="mcp",
            format=ConfigFileFormat.JSON,
            entry_style=McpEntryStyle.COMMAND_ARRAY,
        ),
    ),
}


def descriptor_for(agent_type: AgentType) -> AgentDescriptor:
    try:
        return AGENT_DESCRIPTORS[agent_type]
    except KeyError:  # pragma: no cover - every enum value has a record
        raise AssertionError(f"no descriptor for AgentType {agent_type!r}") from None


# An ``enabled`` flag used to sit on the descriptor, gating whether a type was
# offered by auto-detect. It was True for every record it ever held, and it
# gated discovery only while registration accepted any manifest type anyway —
# so its only reachable effect would have been hiding an agent from the one
# screen that helps a user add it. Withdrawing an agent means removing it from
# ``AgentType`` and this manifest, which stops registration too; 0031 and 0048
# are how that was actually done.
