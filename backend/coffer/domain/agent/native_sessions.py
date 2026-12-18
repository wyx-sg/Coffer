"""Shared models and errors for an agent's native sessions and their channel
conversations (spec agent-registry "List every agent's sessions in one list",
"Rename and delete a native session through the agent").

The agents keep their conversations themselves; Coffer renames and deletes
native sessions through each type's source and lists only the channel
conversations (spec agent-registry "List an agent's channel conversations with
title and search").
"""

from __future__ import annotations

import re
from dataclasses import dataclass

from coffer.domain.error_base import CofferError

#: What a session id may look like on the wire (UUIDs, OpenCode's ``ses_…``,
#: OpenCode's ``session-…``). Checked before the id reaches an agent's
#: API or a command line; none of these characters means anything to a shell.
SESSION_ID_PATTERN = r"^[A-Za-z0-9_-]{1,128}$"
_SESSION_ID = re.compile(SESSION_ID_PATTERN)


def is_session_id(value: str) -> bool:
    """Whether *value* is shaped like a session id."""
    return _SESSION_ID.fullmatch(value) is not None


class UnsupportedAgentType(CofferError):  # noqa: N818
    """The agent's type has no native-session support. Maps to 400."""

    code = "AGENT_TYPE_UNSUPPORTED"

    def __init__(self, agent_type: str) -> None:
        super().__init__(f"agent type {agent_type!r} has no native sessions to manage")
        self.agent_type = agent_type


class NativeSessionNotFound(CofferError):  # noqa: N818
    """The agent holds no session with this id. Maps to 404."""

    code = "NATIVE_SESSION_NOT_FOUND"

    def __init__(self, session_id: str) -> None:
        super().__init__(f"no such session: {session_id}")
        self.session_id = session_id


class NativeSessionInvalid(CofferError):  # noqa: N818
    """The agent refused the request as malformed (an id it cannot parse, an
    empty title). Maps to 400."""

    code = "NATIVE_SESSION_INVALID"


class NativeSessionBusy(CofferError):  # noqa: N818
    """Another process has the session open for writing (a Codex App window, a
    terminal), so the agent refuses to change it. Maps to 409."""

    code = "NATIVE_SESSION_BUSY"


@dataclass(frozen=True)
class SessionPlace:
    """Which chat and thread of its channel a conversation lives in."""

    chat_kind: str | None = None
    thread: bool = False
    parallel_mark: str | None = None
    chat_name: str | None = None


@dataclass(frozen=True)
class SessionChannel:
    """The channel a conversation is driven from (its binding)."""

    channel_uid: str
    #: The channel's label now; ``None`` once the channel was deleted.
    channel: str | None
    chat_id: str
    #: The channel's type key; ``None`` once the channel was deleted.
    platform: str | None = None
    place: SessionPlace | None = None


@dataclass(frozen=True)
class SessionConversation:
    """The channel conversation a session id belongs to."""

    conversation_id: str
    running: bool
    channel: SessionChannel | None = None
