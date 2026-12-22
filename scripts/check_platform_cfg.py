#!/usr/bin/env python3
"""Enforce platform-specific #[cfg(target_os = ...)] whitelist (coffer-infra and coffer-desktop only)."""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
CRATES_DIR = ROOT / "crates"
ALLOWED_CRATES = frozenset({"coffer-infra", "coffer-desktop"})
PATTERN = re.compile(r"cfg\s*\([^)]*target_os")


def main() -> int:
    errors: list[str] = []
    checked = 0
    if not CRATES_DIR.is_dir():
        print("check_platform_cfg: OK (no crates/)")
        return 0

    for crate_dir in sorted(p for p in CRATES_DIR.iterdir() if p.is_dir()):
        if crate_dir.name in ALLOWED_CRATES:
            continue
        for rs_file in sorted(crate_dir.rglob("*.rs")):
            checked += 1
            text = rs_file.read_text(encoding="utf-8")
            for lineno, line in enumerate(text.splitlines(), 1):
                if PATTERN.search(line):
                    rel = rs_file.relative_to(ROOT)
                    errors.append(
                        f"{rel}:{lineno}: platform cfg(target_os) is only allowed in {sorted(ALLOWED_CRATES)}"
                    )

    if errors:
        for err in errors:
            print(f"PLATFORM CFG ERROR: {err}", file=sys.stderr)
        return 1

    print(f"check_platform_cfg: OK ({checked} Rust files checked across non-platform crates)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
