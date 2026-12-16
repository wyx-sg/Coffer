#!/usr/bin/env python3
"""Forbid platform-specific #[cfg(target_os = ...)] outside coffer-infra and coffer-desktop."""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
FORBIDDEN_CRATES = ("coffer-domain", "coffer-ipc", "coffer-app", "coffer-daemon", "coffer-cli")
PATTERN = re.compile(r"cfg\s*\([^)]*target_os")


def main() -> int:
    errors: list[str] = []
    checked = 0
    for crate in FORBIDDEN_CRATES:
        src_dir = ROOT / "crates" / crate / "src"
        if not src_dir.is_dir():
            continue
        for rs_file in sorted(src_dir.rglob("*.rs")):
            checked += 1
            text = rs_file.read_text(encoding="utf-8")
            for lineno, line in enumerate(text.splitlines(), 1):
                if PATTERN.search(line):
                    rel = rs_file.relative_to(ROOT)
                    errors.append(
                        f"{rel}:{lineno}: platform cfg(target_os) is only allowed in coffer-infra or coffer-desktop"
                    )

    if errors:
        for err in errors:
            print(f"PLATFORM CFG ERROR: {err}", file=sys.stderr)
        return 1

    print(f"check_platform_cfg: OK ({checked} Rust files checked)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
