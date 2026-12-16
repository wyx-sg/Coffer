#!/usr/bin/env python3
"""Enforce <= 400 lines per Rust source file to prevent AI-generated monoliths."""

from __future__ import annotations

import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
CRATES_DIR = ROOT / "crates"
MAX_LINES = 400


def main() -> int:
    if not CRATES_DIR.is_dir():
        print("check_file_sizes: OK (no crates/ yet)")
        return 0

    errors: list[str] = []
    checked = 0
    for rs_file in sorted(CRATES_DIR.rglob("*.rs")):
        checked += 1
        line_count = len(rs_file.read_text(encoding="utf-8").splitlines())
        if line_count > MAX_LINES:
            rel = rs_file.relative_to(ROOT)
            errors.append(f"{rel}: {line_count} lines (max {MAX_LINES})")

    if errors:
        for err in errors:
            print(f"FILE SIZE ERROR: {err}", file=sys.stderr)
        return 1

    print(f"check_file_sizes: OK ({checked} Rust files <= {MAX_LINES} lines)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
