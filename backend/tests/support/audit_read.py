"""Test-only reader for the audit table.

The Activity page and its ``GET /api/v1/audit`` route are gone; audit writes
remain. Tests that assert on recorded events read them straight from the
application's ``AuditService`` through the same filters the removed route took,
and get a response-shaped object so the assertions stay unchanged.
"""

from __future__ import annotations

import json
from dataclasses import asdict
from datetime import datetime
from typing import Any


class _AuditResponse:
    def __init__(self, body: dict[str, Any]) -> None:
        self.status_code = 200
        self._body = body
        self.text = json.dumps(body, default=str)

    def json(self) -> dict[str, Any]:
        return self._body


def _entry(e: Any) -> dict[str, Any]:
    raw = asdict(e) if hasattr(e, "__dataclass_fields__") else dict(vars(e))
    timestamp = raw.get("timestamp")
    return {
        "id": raw.get("id") or 0,
        "timestamp": timestamp.isoformat() if isinstance(timestamp, datetime) else timestamp,
        "event_type": raw.get("event_type"),
        "resource_kind": raw.get("resource_kind"),
        "resource_name": raw.get("resource_name"),
        "actor": raw.get("actor"),
        "details": raw.get("details"),
        "trace_id": raw.get("trace_id"),
        "conversation_id": raw.get("conversation_id"),
        "turn_id": raw.get("turn_id"),
    }


def _merged(params: dict[str, Any] | None, query: dict[str, Any]) -> dict[str, Any]:
    merged = dict(params or {})
    merged.update(query)
    return merged


async def _read_audit(merged: dict[str, Any]) -> _AuditResponse:
    from coffer.surfaces.http.dependencies import get_audit_service, get_resource_service

    svc = get_audit_service()
    resources = get_resource_service()
    limit = int(merged.get("limit", 50))
    resource_uid = merged.get("resource_uid")
    kwargs = {
        "kind": merged.get("kind"),
        "event_type": merged.get("event_type"),
        "event_prefix": merged.get("event_prefix"),
        "nature": merged.get("nature"),
        "trace_id": merged.get("trace_id"),
        "q": merged.get("q"),
        "q_types": tuple(merged.get("q_type") or ()),
    }
    since = merged.get("since")
    since_dt = datetime.fromisoformat(since) if isinstance(since, str) else since
    resource = await resources.get(resource_uid) if resource_uid is not None else None
    page = await svc.page(
        resource=resource,
        since=since_dt,
        limit=limit,
        cursor=merged.get("cursor"),
        **kwargs,
    )
    total = await svc.count(resource=resource, since=since_dt, **kwargs)
    return _AuditResponse(
        {
            "entries": [_entry(e) for e in page.items],
            "next_cursor": page.next_cursor,
            "total": total,
        }
    )


def audit_get(client: Any, params: dict[str, Any] | None = None, **query: Any) -> _AuditResponse:
    """Synchronous TestClient variant."""
    merged = _merged(params, query)
    return client.portal.call(lambda: _read_audit(merged))


async def audit_get_async(
    client: Any, params: dict[str, Any] | None = None, **query: Any
) -> _AuditResponse:
    """Asynchronous AsyncClient variant."""
    return await _read_audit(_merged(params, query))
