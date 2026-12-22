#!/usr/bin/env python3
"""Enforce desktop UI engineering guardrails:
1. Zero hardcoded hex colors in `src/pages/` and `src/components/` (CSS tokens only).
2. Maximum 500 lines per `.ts`/`.tsx` file (with non-increasing ratchet for legacy monoliths).
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
UI_SRC = ROOT / "crates" / "coffer-desktop" / "ui" / "src"
MAX_LINES = 500

# Strictly non-increasing line-count ratchet for existing files > 500 lines.
LINE_RATCHET: dict[str, int] = {
    "crates/coffer-desktop/ui/src/pages/KnowledgePage.tsx": 1855,
    "crates/coffer-desktop/ui/src/pages/ToolsPage.tsx": 1199,
    "crates/coffer-desktop/ui/src/pages/SyncPage.tsx": 1030,
    "crates/coffer-desktop/ui/src/pages/SettingsPage.tsx": 883,
    "crates/coffer-desktop/ui/src/pages/ChannelsPage.tsx": 848,
    "crates/coffer-desktop/ui/src/components/AppUi.tsx": 741,
    "crates/coffer-desktop/ui/src/pages/ProvidersPage.tsx": 703,
    "crates/coffer-desktop/ui/src/pages/SkillsPage.tsx": 701,
    "crates/coffer-desktop/ui/src/pages/AgentsPage.tsx": 692,
    "crates/coffer-desktop/ui/src/types.ts": 690,
    "crates/coffer-desktop/ui/src/pages/SecretsPage.tsx": 540,
}

HEX_COLOR_RE = re.compile(r"(?<![A-Za-z0-9_])#[0-9a-fA-F]{3,8}\b")


def main() -> int:
    errors: list[str] = []
    checked = 0

    for ts_file in sorted(UI_SRC.rglob("*.ts*")):
        if ts_file.suffix not in {".ts", ".tsx"}:
            continue
        checked += 1
        rel = ts_file.relative_to(ROOT).as_posix()
        text = ts_file.read_text(encoding="utf-8")
        lines = text.splitlines()

        # 1. File size gate (with ratchet for legacy monoliths).
        limit = LINE_RATCHET.get(rel, MAX_LINES)
        if len(lines) > limit:
            errors.append(f"{rel}: {len(lines)} lines exceeds limit {limit}")

        # 2. Zero hardcoded hex colors in pages/ and components/ (excluding brand SVG vector definitions).
        if ("/src/pages/" in rel or "/src/components/" in rel) and "/components/brand/" not in rel:
            for lineno, line in enumerate(lines, 1):
                if HEX_COLOR_RE.search(line):
                    errors.append(
                        f"{rel}:{lineno}: hardcoded hex color forbidden in UI components/pages; use CSS design tokens"
                    )

    if errors:
        for err in errors:
            print(f"UI HYGIENE ERROR: {err}", file=sys.stderr)
        return 1

    print(f"check_ui_hygiene: OK ({checked} TS/TSX files checked; zero hardcoded hex colors)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
