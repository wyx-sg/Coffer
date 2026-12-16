"""One-time move of the retired memory hub into a knowledge collection (spec
knowledge "Move the memory hub into a knowledge collection once").

Earlier builds kept memory as Markdown files under ``vault/memory/projects/
<project>/``. The memory layer is gone, and its files become ordinary
knowledge: at a daemon start, when ``vault/memory/`` holds any file, a
collection is created from the ``blank`` template — named ``memory``, or the
first free ``memory-2``, ``memory-3`` … when that name is taken — and every
file moves to the same relative path inside it, so ``memory/projects/<p>/x.md``
becomes ``knowledge/<collection>/projects/<p>/x.md`` with its bytes unchanged.
The collection's resource file, its README, the moved files and the hub's
deletion land as **one** vault commit, so vault sync carries the move to the
person's other machines as one change and History can put the folder back. A
hub with no file in it (only empty folders, or hidden files a knowledge
collection would not carry) is removed and no collection is created.

Idempotent: once ``vault/memory/`` is gone it does nothing. It runs at every
start before the knowledge sweep's first round, until a later release deletes
it (``docs/TODO.md``). A failure is logged, leaves the hub where it was and is
tried again at the next start; it never stops the daemon.
"""

from __future__ import annotations

import logging
import os
import pathlib
import shutil
import uuid
from collections.abc import Iterable
from datetime import UTC, datetime

from coffer.domain.vault.document import ResourceDocument
from coffer.domain.vault.layout import KNOWLEDGE, StorageClass
from coffer.domain.vault.writers import OP_LAYOUT, WRITER_DAEMON, CommitMeta
from coffer.domain.vault.writes import Expect
from coffer.infrastructure.knowledge.collection_files import blank_readme
from coffer.infrastructure.vault.resource_files import ResourceFiles
from coffer.infrastructure.vault.writer import VaultWriter

log = logging.getLogger(__name__)

#: The retired hub's top-level folder in the vault.
HUB = "memory"
#: The name the collection takes, or the stem of ``memory-2``, ``memory-3`` ….
COLLECTION = "memory"
#: The knowledge kind's resource kind.
_KIND = "knowledge"
_README = "README.md"
_DESCRIPTION = (
    "Notes about the developer and their projects, moved here from Coffer's retired memory hub."
)


def _hidden(relpath: str) -> bool:
    return any(part.startswith(".") for part in relpath.split("/"))


def hub_files(vault: pathlib.Path) -> list[str]:
    """Every file under the hub a collection would carry, hub-relative and
    sorted. Hidden files and folders are left out: the hub only ever held
    Markdown, so they are OS litter (``.DS_Store``); they go with the hub, and
    a tracked one stays in the vault's History."""
    hub = vault / HUB
    found: list[str] = []
    for root, dirs, files in os.walk(hub):
        dirs[:] = [d for d in dirs if not d.startswith(".")]
        for name in files:
            rel = (pathlib.Path(root) / name).relative_to(hub).as_posix()
            if not _hidden(rel):
                found.append(rel)
    return sorted(found)


def free_name(taken: Iterable[str], knowledge_root: pathlib.Path) -> str:
    """``memory``, or the first ``memory-N`` (N from 2) no collection holds."""
    names = set(taken)
    n = 1
    while True:
        name = COLLECTION if n == 1 else f"{COLLECTION}-{n}"
        if name not in names and not (knowledge_root / name).exists():
            return name
        n += 1


def _hub_paths(writer: VaultWriter) -> list[str]:
    """Every vault path the hub holds, on disk or at ``HEAD``, hidden included,
    so the commit records the whole folder going."""
    root = writer.repo.root
    found = dict.fromkeys(writer.repo.tree("HEAD", HUB))
    for dirpath, _dirs, files in os.walk(root / HUB):
        for name in files:
            found.setdefault((pathlib.Path(dirpath) / name).relative_to(root).as_posix())
    return sorted(found)


def move_memory_hub(
    *, writer: VaultWriter, files: ResourceFiles, taken: Iterable[str]
) -> str | None:
    """Move ``vault/memory/`` into a new collection, or remove it when it holds
    no file. ``taken`` names the collections already registered. Answers the
    new collection's name, or ``None`` when none was created (blocking; run it
    in a thread)."""
    vault = writer.repo.root
    hub = vault / HUB
    if not hub.exists():
        return None
    moving = hub_files(vault)
    if not moving:
        _remove_empty_hub(writer)
        return None
    name = free_name(taken, vault / KNOWLEDGE)
    uid = uuid.uuid4().hex
    resource_path = files.free_path(StorageClass.VAULT, _KIND, name, uid)
    doc = ResourceDocument(
        uid=uid,
        kind=_KIND,
        name=name,
        config={},
        created_at=datetime.now(tz=UTC).isoformat(),
    )
    meta = CommitMeta(
        WRITER_DAEMON,
        OP_LAYOUT,
        f"Move the memory hub into knowledge collection {name}",
        collection=name,
    )
    with writer.begin(meta) as txn:
        txn.write(resource_path, doc.to_bytes(), Expect.ABSENT)
        if _README not in moving:
            readme = blank_readme(name, _DESCRIPTION).encode("utf-8")
            txn.write(f"{KNOWLEDGE}/{name}/{_README}", readme, Expect.ABSENT)
        for rel in moving:
            data = (hub / rel).read_bytes()
            txn.write(f"{KNOWLEDGE}/{name}/{rel}", data, Expect.ABSENT)
        for path in _hub_paths(writer):
            txn.touch(path)
            (vault / path).unlink(missing_ok=True)
    shutil.rmtree(hub, ignore_errors=True)
    log.info("knowledge.memory_hub.moved collection=%s files=%d", name, len(moving))
    return name


def _remove_empty_hub(writer: VaultWriter) -> None:
    """Remove a hub that holds no file a collection would carry: one commit
    when ``HEAD`` tracked anything in it, none otherwise."""
    paths = _hub_paths(writer)
    tracked = set(writer.repo.tree("HEAD", HUB))
    if tracked:
        meta = CommitMeta(WRITER_DAEMON, OP_LAYOUT, "Remove the empty memory hub")
        with writer.begin(meta) as txn:
            for path in paths:
                txn.touch(path)
                (writer.repo.root / path).unlink(missing_ok=True)
    shutil.rmtree(writer.repo.root / HUB, ignore_errors=True)
    log.info("knowledge.memory_hub.removed_empty")


__all__ = ["COLLECTION", "HUB", "free_name", "hub_files", "move_memory_hub"]
