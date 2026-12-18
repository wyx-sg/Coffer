"""The config-file store port — the filesystem writes Coffer's own writers use.

Defined in the application layer and implemented in ``infrastructure/agent/config_file_store.py``
(Contract 2b): atomic writes, backups and fingerprints are what the MCP, provider and
retired-hook writers share. The read-only config-files listing and preview live nowhere
any more; the person reads and edits an agent's files with their own tools.
"""

from __future__ import annotations

import pathlib
from typing import Protocol


class ConfigFileStorePort(Protocol):
    """Filesystem operations for agent config files. Implemented in infrastructure."""

    def read_text(self, path: pathlib.Path) -> str | None:
        """Return file text, or ``None`` if the file does not exist."""
        ...

    def write_text_atomic(self, path: pathlib.Path, text: str) -> None:
        """Atomically write ``text`` to ``path`` (temp file + rename).

        Creates parent directories as needed. Every write first copies the prior content to a
        timestamped file under ``~/.coffer/config-backups/`` (never next to the
        file). These are the user's own config files, so a RUN of bad edits has
        to be recoverable, not just the last one; the ``config_backups``
        retention policy bounds the folder and keeps each file's newest.

        The adapter also accepts an ``expected_fingerprint`` keyword for an
        optimistic staleness check; it is absent from this port because the
        callers that want it (``application.provider.projector``) declare their own narrower port
        that includes it.
        """
        ...

    def delete_with_backup(self, path: pathlib.Path) -> bool:
        """Copy content to a timestamped backup in Coffer's folder, as a write
        does, then remove the file.

        Returns ``False`` when the file is already absent.
        """
        ...

    def fingerprint(self, text: str | None) -> str:
        """sha256 hex-digest of the content; ``""`` for a missing file (text=None)."""
        ...
