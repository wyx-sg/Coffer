"""The native-session source of each agent type, bound to its type.

``infrastructure/agent`` is where agent types may be named, so the pairing of
type and adapter lives here. The channel conversation index supplies the list;
each source here renames and deletes a session through the agent itself.
"""

from __future__ import annotations

from collections.abc import Mapping

from coffer.application.agent.native_session_service import NativeSessionSource
from coffer.domain.agent.types import AgentType
from coffer.infrastructure.agent.claude_native_sessions import ClaudeNativeSessions
from coffer.infrastructure.agent.cli_native_sessions import OpenCodeNativeSessions
from coffer.infrastructure.agent.codex_native_sessions import CodexNativeSessions, SessionFactory
from coffer.infrastructure.platform.user_path import user_path_env, which_on_user_path


def native_session_sources(
    codex_session_factory: SessionFactory,
) -> Mapping[AgentType, NativeSessionSource]:
    return {
        AgentType.CLAUDE_CODE: ClaudeNativeSessions(),
        AgentType.CODEX: CodexNativeSessions(codex_session_factory),
        AgentType.OPENCODE: OpenCodeNativeSessions(which=which_on_user_path, env=user_path_env),
    }


__all__ = ["native_session_sources"]
