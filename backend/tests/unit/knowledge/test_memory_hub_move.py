"""Naming and listing for the memory hub's one-time move (spec knowledge
"Move the memory hub into a knowledge collection once")."""

from __future__ import annotations

import pathlib

from coffer.infrastructure.knowledge.memory_hub_move import free_name, hub_files


def test_the_collection_takes_memory_or_the_next_free_number(tmp_path: pathlib.Path) -> None:
    assert free_name([], tmp_path) == "memory"
    assert free_name(["memory"], tmp_path) == "memory-2"
    (tmp_path / "memory-2").mkdir()
    assert free_name(["memory", "memory-3"], tmp_path) == "memory-4"


def test_hub_files_leave_hidden_entries_out(tmp_path: pathlib.Path) -> None:
    hub = tmp_path / "memory" / "projects"
    (hub / "p" / ".cache").mkdir(parents=True)
    (hub / "p" / "a.md").write_text("a")
    (hub / "p" / ".DS_Store").write_text("x")
    (hub / "p" / ".cache" / "c.md").write_text("c")
    (hub / "q").mkdir()
    assert hub_files(tmp_path) == ["projects/p/a.md"]
