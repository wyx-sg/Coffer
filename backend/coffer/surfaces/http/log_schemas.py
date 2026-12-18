"""Wire shapes of the MCP invocation log.

The list pages by an opaque cursor (spec resource-framework "Page growing lists
by an opaque cursor"): its answer carries ``next_cursor``, null on the last page.
"""

from __future__ import annotations

from datetime import datetime
from typing import Literal

from pydantic import BaseModel, Field

# --- MCP invocations ---


class InvocationOut(BaseModel):
    #: The row's id in the log — stable, unique, and the tie-break of its order.
    id: int
    timestamp: datetime
    #: Which upstream server the call went to — the value actually recorded in
    #: the log, and what to filter or link by. Required, not optional: the
    #: cross-server timeline is unreadable without it, and the per-server route
    #: knows it too. It is a resource uid, except for ``BUILTIN_SERVER_UID``
    #: ("coffer"), the sentinel Coffer's own built-in tools log under; a uid
    #: whose server has since been deleted resolves to nothing as well.
    resource_uid: str
    #: The same server's label, resolved at read time by the route, so the
    #: timeline is readable without a client holding the whole resource list.
    #: Null when ``resource_uid`` resolves to no resource — a deleted server, or
    #: the built-in sentinel — which is where a client falls back to showing the
    #: uid's own text. Nullable but NOT defaulted: a projection that forgot to
    #: resolve would otherwise silently emit null for every row.
    resource_name: str | None
    #: ``domain.mcp.capability.CapabilityType``, spelled out: this module is
    #: kind-agnostic core and may not import the mcp kind.
    capability_type: Literal["tool", "resource", "prompt"]
    capability_key: str
    duration_ms: int
    status: Literal["ok", "error", "timeout", "denied"]
    error_message: str | None = None
    session_id: str | None = None
    #: The ``/mcp`` request's trace id, the key that joins this call to the
    #: audit rows and daemon log lines it caused. Null on rows logged before
    #: correlation ids existed.
    trace_id: str | None = None
    #: The agent whose session made the call — the uid its shim reported — or
    #: null when the session reported none. Nullable but NOT defaulted, like
    #: ``resource_name``: the projection sets it on every row.
    agent_uid: str | None
    #: The environment a custom-tool call was made in; null for any other call.
    environment: str | None = None


class CallContentSettingOut(BaseModel):
    """Whether calls record their arguments and results on this machine."""

    enabled: bool


class CallContentSettingIn(BaseModel):
    enabled: bool


class InvocationListOut(BaseModel):
    """One page of the invocation log, newest first."""

    invocations: list[InvocationOut]
    #: Continues the list after ``invocations``; null exactly on the last page.
    next_cursor: str | None
    total: int = Field(
        description=(
            "How many rows match the filters, across every page; the cursor does not change it."
        )
    )
