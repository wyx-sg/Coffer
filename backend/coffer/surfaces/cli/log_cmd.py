"""``coffer log mcp`` — one MCP server's call history.

Reads the same route the MCP server page reads: ``GET /resources/mcp_server/{uid}/invocations``.
Each read pages by the route's cursor: a page with more after it ends with the
``--cursor`` value that reads the next one, and ``--json`` prints the route's
answer, ``next_cursor`` included. ``--since`` takes an ISO 8601 instant or an
age such as ``90s``, ``30m``, ``1h`` or ``2d``, turned into an instant here so
the route receives the one form it accepts.
"""

from __future__ import annotations

import json as _json
import re
from datetime import UTC, datetime, timedelta
from typing import Any

import typer
from rich.console import Console
from rich.table import Table

from coffer.surfaces.cli import _client as _cli_client
from coffer.surfaces.cli import _io
from coffer.surfaces.cli._resolve import resolve_uid

app = typer.Typer(help="Read one MCP server's call history")
_console = Console()

_AGE = re.compile(r"^(\d+)([smhd])$")
_UNIT = {"s": "seconds", "m": "minutes", "h": "hours", "d": "days"}

_SINCE_HELP = "ISO 8601 instant, or an age such as 30m, 1h, 2d"
_CURSOR_HELP = "Read the page after this one: the next_cursor a previous read printed"
_TRACE_HELP = (
    "Only records of one request or turn: the trace id an audit row, an MCP call, "
    "a log line or an X-Coffer-Trace header carries"
)


def since_instant(raw: str | None, *, now: datetime | None = None) -> str | None:
    """``raw`` as an ISO 8601 instant; an age counts back from now."""
    if raw is None:
        return None
    age = _AGE.match(raw.strip())
    if age:
        delta = timedelta(**{_UNIT[age.group(2)]: int(age.group(1))})
        return ((now or datetime.now(tz=UTC)) - delta).isoformat()
    try:
        datetime.fromisoformat(raw)
    except ValueError:
        typer.echo(f"--since takes an ISO 8601 instant or an age like 1h, got {raw!r}", err=True)
        raise typer.Exit(2) from None
    return raw


def _verbose(ctx: typer.Context) -> bool:
    return bool((ctx.obj or {}).get("verbose", False))


@app.command("mcp")
def mcp(
    ctx: typer.Context,
    server: str = typer.Option(..., "--server", help="The MCP server's name or uid"),
    status_filter: str | None = typer.Option(
        None,
        "--status",
        help="ok | error | timeout | denied",
    ),
    since: str | None = typer.Option(None, "--since", help=_SINCE_HELP),
    limit: int = typer.Option(20, "--limit", min=1, max=500, help="Most calls to print"),
    cursor: str | None = typer.Option(None, "--cursor", help=_CURSOR_HELP),
    trace: str | None = typer.Option(None, "--trace", help=_TRACE_HELP),
    agent_uid: str | None = typer.Option(
        None, "--agent-uid", help="Only the calls made by this agent's sessions (its uid)"
    ),
    output_json: bool = typer.Option(False, "--json", help="JSON output for scripts"),
) -> None:
    """Read one MCP server's invocation log, newest first."""
    verbose = _verbose(ctx)
    params: dict[str, Any] = {"limit": limit}
    if status_filter is not None:
        params["status"] = status_filter
    if since is not None:
        params["since"] = since_instant(since)
    if cursor is not None:
        params["cursor"] = cursor
    if trace is not None:
        params["trace_id"] = trace
    if agent_uid is not None:
        params["agent_uid"] = agent_uid
    with _io.client(as_json=output_json) as c:
        server_uid = resolve_uid(c, "mcp_server", server, verbose=verbose, as_json=output_json)
        r = c.get(f"/resources/mcp_server/{server_uid}/invocations", params=params)
        _cli_client.check(r, verbose=verbose, as_json=output_json)
    body = r.json()
    if output_json:
        # The route's answer as it is: its invocations and its next_cursor.
        typer.echo(_json.dumps(body, indent=2))
        return
    rows = body["invocations"]
    table = Table(title=f"{server} invocations (last {limit})")
    table.add_column("Time")
    for col in ("Type", "Key", "Duration (ms)", "Status", "Trace", "ID"):
        table.add_column(col)
    for inv in rows:
        table.add_row(
            str(inv["timestamp"]),
            inv["capability_type"],
            inv["capability_key"],
            str(inv["duration_ms"]),
            inv["status"],
            inv.get("trace_id") or "",
            str(inv["id"]),
        )
    _console.print(table)
    _next_page_hint(body.get("next_cursor"))


def _next_page_hint(next_cursor: str | None) -> None:
    """End a page that has more after it with the flag that reads the next one."""
    if next_cursor:
        typer.echo(f"More entries follow: add --cursor {next_cursor}")
