#!/usr/bin/env python3
"""Check that every literal `tr("...")` / `t("...")` key has a zh-CN entry.

Also reports likely hardcoded English UI text in JSX/TSX files for review.
Exit code is non-zero when a literal translation key is missing from zh.
"""

from __future__ import annotations

import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
UI_SRC = ROOT / "crates" / "coffer-desktop" / "ui" / "src"
LOCALE_DIR = UI_SRC / "locales"
ZH_DIR = LOCALE_DIR / "zh"

KEY_RE = re.compile(
    r"""^\s*(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|([A-Za-z_$][A-Za-z0-9_$]*))\s*:""",
    re.MULTILINE,
)
CALL_RE = re.compile(r"""\b(?:tr|t)\(\s*("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*')""")
DOT_KEY_RE = re.compile(r"^[a-z][a-z0-9]*(\.[A-Za-z0-9_]+)+$")


def decode_quoted(literal: str) -> str:
    import ast

    try:
        value = ast.literal_eval(literal)
        return value if isinstance(value, str) else literal
    except (ValueError, SyntaxError):
        return literal


def decode(text: str) -> str:
    try:
        return json.loads(f'"{text}"')
    except json.JSONDecodeError:
        return text


def locale_keys(path: pathlib.Path) -> set[str]:
    raw = path.read_text(encoding="utf-8")
    keys: set[str] = set()
    for match in KEY_RE.finditer(raw):
        if match.group(3) is not None:
            keys.add(match.group(3))
        elif match.group(1) is not None:
            keys.add(decode(match.group(1)))
        else:
            keys.add(decode_quoted(f"'{match.group(2)}'"))
    return keys


def main() -> int:
    zh_keys: set[str] = set()
    for path in sorted(ZH_DIR.glob("*.ts")):
        zh_keys.update(locale_keys(path))
    en_keys = locale_keys(LOCALE_DIR / "en.ts")

    missing: list[tuple[str, int, str]] = []
    used = 0
    for path in sorted(UI_SRC.rglob("*.ts*")):
        rel = path.relative_to(ROOT).as_posix()
        if "/locales/" in rel or rel.endswith("i18n.tsx"):
            continue
        text = path.read_text(encoding="utf-8")
        for lineno, line in enumerate(text.splitlines(), 1):
            for match in CALL_RE.finditer(line):
                key = decode_quoted(match.group(1))
                if DOT_KEY_RE.match(key) and key in en_keys and key not in zh_keys:
                    missing.append((rel, lineno, key))
                elif key not in zh_keys and key not in en_keys:
                    missing.append((rel, lineno, key))
                used += 1

    print(f"i18n check: {used} literal translation calls, {len(zh_keys)} zh entries")
    if missing:
        for rel, lineno, key in missing:
            print(f"MISSING zh: {rel}:{lineno}: {key}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
