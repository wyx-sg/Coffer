"""/api/v1/agents/{uid}/mcp-entries routes (spec agent-registry agent workspace).

MCP entries in the agent's OWN config files, derived at read time —
nothing is stored. Env/header VALUES never cross HTTP: the listing and the
one-entry read expose key names only (plus which keys look secret-like), and
the one-entry read withholds the value of any other secret-looking key.
Domain errors map centrally via surfaces/http/errors.py; the one exception is
adopt's name-conflict 409, which needs a ``suggested_name`` detail and so
builds the envelope explicitly with :func:`coffer.surfaces.http.errors.error_response`.
"""

from __future__ import annotations

from typing import Any, Literal

from fastapi import APIRouter, Depends, Response, status
from pydantic import BaseModel

from coffer.application.agent.mcp_entry_service import McpEntryDetail, ParseErrorInfo
from coffer.domain.agent.config import AgentConfig
from coffer.domain.agent.mcp_entries import McpEntry
from coffer.domain.agent.mcp_entry_redact import redacted_config
from coffer.domain.agent.mcp_entry_secrets import masked_extra, secret_env_keys
from coffer.domain.errors import ResourceAlreadyExists
from coffer.surfaces.http.agent_dependencies import get_agent_service
from coffer.surfaces.http.agent_type_path import resolve_agent_path
from coffer.surfaces.http.auth import require_token
from coffer.surfaces.http.dependencies import get_actor as _actor
from coffer.surfaces.http.errors import error_response
from coffer.surfaces.http.workspace_dependencies import (
    get_agent_mcp_entry_service,
)

router = APIRouter(
    prefix="/api/v1/agents",
    tags=["agents"],
    dependencies=[Depends(require_token), Depends(resolve_agent_path)],
)


class McpEntryOut(BaseModel):
    name: str
    source: str
    #: Absolute path of the file the entry came from; null when unknown.
    source_path: str | None = None
    transport: Literal["stdio", "http"]
    command: str | None
    args: list[str]
    # KEY NAMES ONLY — env/header values may carry secrets and never cross HTTP.
    env_keys: list[str]
    secret_keys: list[str]
    url: str | None
    header_keys: list[str]
    enabled: bool | None
    is_coffer: bool
    matches_resource: str | None
    #: The old HTTP+SSE transport: listed, but it cannot be adopted.
    legacy_sse: bool = False


class McpEntryFieldOut(BaseModel):
    key: str
    # None when masked: a secret-looking key's value never crosses HTTP.
    value: str | None
    masked: bool


class McpEntryDetailOut(McpEntryOut):
    """One entry in full — the listing's fields plus the file it came from, its
    working directory and every other key it carries (secret-looking ones masked)."""

    path: str
    cwd: str | None
    extra: list[McpEntryFieldOut]
    # The entry exactly as the agent's file holds it (one JSON object), every
    # env/header value and secret-looking value replaced by a mask.
    config: dict[str, Any]


class ParseErrorOut(BaseModel):
    source: str
    path: str
    error: str


class McpEntriesOut(BaseModel):
    items: list[McpEntryOut]
    parse_errors: list[ParseErrorOut]


class McpEntryAdopt(BaseModel):
    source: str | None = None
    new_name: str | None = None
    # Maps secret-looking env/header KEY names to secret refs; the VALUES
    # are encrypted into the secret store server-side, never into the
    # resource config.
    secrets: dict[str, str] | None = None


class AdoptedOut(BaseModel):
    """The resource adoption just created.

    ``uid`` is here because this is the only moment the caller learns the new
    resource exists, and it is the only value that will still address it after
    the user renames it — a client that wants to open what it just adopted has
    to hold this, not the label beside it.
    """

    uid: str
    kind: str
    name: str


def _entry_out(e: McpEntry) -> McpEntryOut:
    return McpEntryOut(
        name=e.name,
        source=e.source,
        source_path=e.source_path or None,
        transport=e.transport,
        command=e.command,
        args=list(e.args),
        env_keys=sorted(e.env),
        secret_keys=secret_env_keys({**e.env, **e.headers}),
        url=e.url,
        header_keys=sorted(e.headers),
        enabled=e.enabled,
        is_coffer=e.is_coffer,
        matches_resource=e.matches_resource,
        legacy_sse=e.legacy_sse,
    )


def _entry_detail_out(d: McpEntryDetail) -> McpEntryDetailOut:
    return McpEntryDetailOut(
        **_entry_out(d.entry).model_dump(),
        path=d.path,
        cwd=d.entry.cwd,
        config=redacted_config(d.entry.raw),
        extra=[
            McpEntryFieldOut(key=f.key, value=f.value, masked=f.masked)
            for f in masked_extra(d.entry.extra)
        ],
    )


def _parse_error_out(p: ParseErrorInfo) -> ParseErrorOut:
    return ParseErrorOut(source=p.source, path=p.path, error=p.error)


# ---------------------------------------------------------------------------
# MCP entries
# ---------------------------------------------------------------------------


@router.get("/{uid}/mcp-entries", response_model=McpEntriesOut)
async def list_mcp_entries(
    uid: str,
    svc: Any = Depends(get_agent_mcp_entry_service),  # noqa: B008
) -> McpEntriesOut:
    view = await svc.list_entries(uid)
    return McpEntriesOut(
        items=[_entry_out(e) for e in view.items],
        parse_errors=[_parse_error_out(p) for p in view.parse_errors],
    )


@router.get("/{uid}/mcp-entries/{entry}", response_model=McpEntryDetailOut)
async def get_mcp_entry(
    uid: str,
    entry: str,
    source: str | None = None,
    svc: Any = Depends(get_agent_mcp_entry_service),  # noqa: B008
) -> McpEntryDetailOut:
    return _entry_detail_out(await svc.get_entry(uid, entry, source=source))


@router.delete(
    "/{uid}/mcp-entries/{entry}",
    status_code=status.HTTP_204_NO_CONTENT,
    response_class=Response,
)
async def delete_mcp_entry(
    uid: str,
    entry: str,
    source: str | None = None,
    svc: Any = Depends(get_agent_mcp_entry_service),  # noqa: B008
    actor: str = Depends(_actor),
) -> None:
    await svc.remove_entry(uid, entry, source=source, actor=actor)


@router.post(
    "/{uid}/mcp-entries/{entry}/adopt",
    status_code=status.HTTP_201_CREATED,
    response_model=AdoptedOut,
)
async def adopt_mcp_entry(
    uid: str,
    entry: str,
    body: McpEntryAdopt,
    svc: Any = Depends(get_agent_mcp_entry_service),  # noqa: B008
    agent_svc: Any = Depends(get_agent_service),  # noqa: B008
    actor: str = Depends(_actor),
) -> Any:
    try:
        resource = await svc.adopt(
            uid,
            entry,
            source=body.source,
            new_name=body.new_name,
            secrets=body.secrets,
            actor=actor,
        )
    except ResourceAlreadyExists as e:
        # Spec agent-registry "Adopt a direct MCP entry into Coffer": the
        # conflict response carries a suggested alternative
        # name. Derived from the agent's type so it stays stable + readable.
        agent = await agent_svc.get(uid)
        agent_type = AgentConfig.model_validate(agent.config).type.value
        return error_response(e.code, str(e), details={"suggested_name": f"{entry}-{agent_type}"})
    return AdoptedOut(uid=resource.uid, kind=resource.kind, name=resource.name)
