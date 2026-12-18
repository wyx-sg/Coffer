"""OpenCode's session delete goes through its own command.

The conversation index is the one listing; OpenCode's adapter only deletes a
session through ``opencode session delete`` (spec agent-registry "Delete an
OpenCode session through its own command").
"""

from __future__ import annotations

import json
import pathlib
import sqlite3

import pytest

from coffer.domain.agent.native_sessions import NativeSessionNotFound
from coffer.infrastructure.agent.cli_native_sessions import OpenCodeNativeSessions


def _opencode_db(path: pathlib.Path, table: str) -> pathlib.Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    with sqlite3.connect(path) as conn:
        conn.execute(
            f"CREATE TABLE {table} (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, "
            "directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER, "
            "time_archived INTEGER)"
        )
    return path


def _fake_opencode(tmp_path: pathlib.Path, rc: int, out: str) -> pathlib.Path:
    script = tmp_path / "opencode"
    record = tmp_path / "argv.json"
    script.write_text(
        "#!/usr/bin/env python3\n"
        "import json, os, sys\n"
        f"json.dump({{'argv': sys.argv[1:], 'cfg': os.environ.get('OPENCODE_CONFIG_DIR')}}, "
        f"open({str(record)!r}, 'w'))\n"
        f"print({out!r})\n"
        f"sys.exit({rc})\n"
    )
    script.chmod(0o755)
    return script


@pytest.mark.acceptance(
    spec="agent-registry", scenario="OpenCode deletes a session through its own command"
)
@pytest.mark.parametrize(("table", "standalone"), [("session", False), ("session_v2", True)])
async def test_opencode_deletes_through_its_command(
    tmp_path: pathlib.Path, table: str, standalone: bool
) -> None:
    data = tmp_path / "share"
    _opencode_db(data / "opencode.db", table)
    binary = _fake_opencode(tmp_path, 0, "Session ses_old deleted")
    source = OpenCodeNativeSessions(which=lambda _p: str(binary), env=dict, data_dir=lambda: data)

    await source.delete(tmp_path / "cfg", "ses_old")

    seen = json.loads((tmp_path / "argv.json").read_text())
    expected = ["session", "delete", *(["--standalone"] if standalone else []), "ses_old"]
    assert seen["argv"] == expected
    assert seen["cfg"] == str(tmp_path / "cfg")


async def test_opencode_delete_of_an_unknown_session_is_not_found(tmp_path: pathlib.Path) -> None:
    binary = _fake_opencode(tmp_path, 1, "Error: Session not found: ses_x")
    source = OpenCodeNativeSessions(
        which=lambda _p: str(binary), env=dict, data_dir=lambda: tmp_path
    )
    with pytest.raises(NativeSessionNotFound):
        await source.delete(tmp_path, "ses_x")
