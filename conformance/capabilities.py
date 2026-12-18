"""Single source of truth for conformance capability names.

Every ``@requires(...)`` name must exist in :data:`ALL_CAPABILITIES`. The list
mirrors the shared contract table in the implementation roadmap; do not invent
ad-hoc aliases in test modules.
"""

from __future__ import annotations

import pytest

ALL_CAPABILITIES: frozenset[str] = frozenset(
    {
        # core
        "core.status",
        "core.doctor",
        "core.vault_git",
        "core.secrets_crud",
        "core.http_tools",
        "core.skills_list",
        # channels
        "channels.pairing",
        "channels.owner_gate",
        "channels.persistent_conversation",
        "channels.auto_resume",
        "channels.commands",
        "channels.parallel_threads",
        "channels.group_mention",
        "channels.coalescing",
        "channels.held_queue",
        "channels.cards_buttons",
        "channels.notify_tool",
        "channels.read_thread_tool",
        "channels.people_places",
        "channels.reply_rewrite_chunk",
        "channels.media_voice",
        "channels.quote_forward",
        "channels.health",
        "channels.seatalk",
        "channels.telegram",
        # provider
        "provider.project_claude",
        "provider.project_codex",
        "provider.project_opencode",
        "provider.health",
        "provider.managed_proxy",
        # gateway
        "gateway.mcp_stdio",
        "gateway.mcp_http",
        "gateway.unified_search_call",
        "gateway.dry_run",
        "gateway.risk_policy",
        # secret
        "secret.run_masking",
        "secret.master_key_backup",
        "secret.macos_keychain_touchid",
        # approval
        "approval.external_r3",
        # skill
        "skill.import_local_archive_git",
        "skill.adopt",
        "skill.requires_check",
        "skill.history_rollback",
        "skill.drift",
        # kb
        "kb.lint",
        "kb.search",
        "kb.group_privacy",
        # agents
        "agents.five_hosts",
        "agents.global_instructions",
        "agents.unsync",
        # ops
        "ops.trace_correlation",
        "ops.log_cli",
        "ops.usage_by_task",
        "ops.experiments",
        "ops.sqlite_migrations",
        "ops.launch_agent",
        "ops.uninstall",
        "ops.system_notify",
        "ops.migrate_v1",
        "sync.mvp",
    }
)


def requires(*capabilities: str) -> pytest.MarkDecorator:
    """Return a pytest marker after validating every capability name."""
    unknown = [cap for cap in capabilities if cap not in ALL_CAPABILITIES]
    if unknown:
        raise ValueError(f"Unknown conformance capability name(s): {unknown}")
    if not capabilities:
        raise ValueError("requires() needs at least one capability name")
    return pytest.mark.requires(*capabilities)
