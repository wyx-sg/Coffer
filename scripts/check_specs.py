#!/usr/bin/env python3
"""Validate Coffer OpenSpec files: strict structure and <= 400 char requirement cap."""

from __future__ import annotations

import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SPECS_DIR = ROOT / "openspec" / "specs"
MAX_REQ_CHARS = 400


def main() -> int:
    if not SPECS_DIR.is_dir():
        print(f"ERROR: missing {SPECS_DIR}", file=sys.stderr)
        return 1

    spec_files = sorted(SPECS_DIR.glob("*/spec.md"))
    if not spec_files:
        print("ERROR: no spec.md files found under openspec/specs/", file=sys.stderr)
        return 1

    errors: list[str] = []
    req_count = 0

    for spec in spec_files:
        rel = spec.relative_to(ROOT)
        lines = spec.read_text(encoding="utf-8").splitlines()
        current_title: str | None = None
        body_lines: list[str] = []

        def flush() -> None:
            nonlocal req_count
            if current_title is None:
                return
            req_count += 1
            body = "\n".join(line.strip() for line in body_lines if line.strip())
            if not body:
                errors.append(f"{rel}: empty requirement '{current_title}'")
            elif len(body) > MAX_REQ_CHARS:
                errors.append(
                    f"{rel}: requirement '{current_title}' is {len(body)} chars (max {MAX_REQ_CHARS})"
                )

        for line in lines:
            if line.startswith("### Requirement:"):
                flush()
                current_title = line.removeprefix("### Requirement:").strip()
                body_lines = []
            elif line.startswith("#"):
                flush()
                current_title = None
                body_lines = []
            elif current_title is not None:
                body_lines.append(line)
        flush()

    if errors:
        for err in errors:
            print(f"SPEC ERROR: {err}", file=sys.stderr)
        return 1

    print(f"check_specs: OK ({len(spec_files)} specs, {req_count} requirements <= {MAX_REQ_CHARS} chars)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
