#!/usr/bin/env python3
"""Check UI i18n coverage, dead/orphan translation keys, and unlocalized JSX English text.

- Hard fail when any literal `tr("...")` / `t("...")` key is missing from `locales/zh/`.
- Ratchet orphan translation keys in `locales/zh/` and `locales/en.ts` (strictly non-increasing).
- Ratchet obvious unlocalized hardcoded English JSX text in `pages/` and `components/`.
"""

from __future__ import annotations

import ast
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
UI_SRC = ROOT / "crates" / "coffer-desktop" / "ui" / "src"
LOCALE_DIR = UI_SRC / "locales"
ZH_DIR = LOCALE_DIR / "zh"

# Strictly non-increasing ratchets for pre-existing orphan keys and hardcoded JSX English text.
MAX_ORPHAN_ZH = 53
MAX_ORPHAN_EN = 26
MAX_UNLOCALIZED_JSX = 40

KEY_RE = re.compile(
    r"""^\s*(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|([A-Za-z_$][A-Za-z0-9_$]*))\s*:""",
    re.MULTILINE,
)
CALL_RE = re.compile(r"""\b(?:tr|t)\(\s*("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*')""")
DOT_KEY_RE = re.compile(r"^[a-z][a-z0-9]*(\.[A-Za-z0-9_]+)+$")
JSX_ENGLISH_RE = re.compile(r">\s*([A-Z][a-z]+(?:\s+[A-Za-z][a-z]+)+)\s*<")
IGNORE_JSX_TOKENS = frozenset(
    {
        "Claude Code",
        "Coffer",
        "GitHub",
        "Homebrew",
        "OpenAI",
        "OpenCode",
        "SeaTalk",
        "Telegram",
        "Touch ID",
    }
)


def decode_quoted(literal: str) -> str:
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
    unlocalized_jsx: list[tuple[str, int, str]] = []
    used_calls: set[str] = set()
    all_code_parts: list[str] = []
    used = 0

    for path in sorted(UI_SRC.rglob("*.ts*")):
        rel = path.relative_to(ROOT).as_posix()
        if "/locales/" in rel or rel.endswith("i18n.tsx") or "/__tests__/" in rel:
            continue
        text = path.read_text(encoding="utf-8")
        all_code_parts.append(text)
        for match in CALL_RE.finditer(text):
            key = decode_quoted(match.group(1))
            used_calls.add(key)
            lineno = text.count("\n", 0, match.start()) + 1
            if DOT_KEY_RE.match(key) and key in en_keys and key not in zh_keys:
                missing.append((rel, lineno, key))
            elif key not in zh_keys and key not in en_keys:
                missing.append((rel, lineno, key))
            used += 1

        if path.suffix == ".tsx" and ("/src/pages/" in rel or "/src/components/" in rel):
            for match in JSX_ENGLISH_RE.finditer(text):
                phrase = match.group(1).strip()
                if phrase in IGNORE_JSX_TOKENS:
                    continue
                lineno = text.count("\n", 0, match.start()) + 1
                unlocalized_jsx.append((rel, lineno, phrase))

    all_code = "\n".join(all_code_parts)
    orphans_zh = sorted(
        k for k in zh_keys if k not in used_calls and f'"{k}"' not in all_code and f"'{k}'" not in all_code
    )
    orphans_en = sorted(
        k for k in en_keys if k not in used_calls and f'"{k}"' not in all_code and f"'{k}'" not in all_code
    )

    print(
        f"i18n check: {used} literal calls, {len(zh_keys)} zh entries, "
        f"{len(orphans_zh)}/{MAX_ORPHAN_ZH} orphan zh, {len(orphans_en)}/{MAX_ORPHAN_EN} orphan en, "
        f"{len(unlocalized_jsx)}/{MAX_UNLOCALIZED_JSX} unlocalized JSX"
    )
    failed = False
    if missing:
        failed = True
        for rel, lineno, key in missing:
            print(f"MISSING zh: {rel}:{lineno}: {key}", file=sys.stderr)
    if len(orphans_zh) > MAX_ORPHAN_ZH:
        failed = True
        print(
            f"ORPHAN zh keys exceeded ratchet ({len(orphans_zh)} > {MAX_ORPHAN_ZH}): {orphans_zh[:10]}",
            file=sys.stderr,
        )
    if len(orphans_en) > MAX_ORPHAN_EN:
        failed = True
        print(
            f"ORPHAN en keys exceeded ratchet ({len(orphans_en)} > {MAX_ORPHAN_EN}): {orphans_en[:10]}",
            file=sys.stderr,
        )
    if len(unlocalized_jsx) > MAX_UNLOCALIZED_JSX:
        failed = True
        for rel, lineno, phrase in unlocalized_jsx[:15]:
            print(f"UNLOCALIZED JSX: {rel}:{lineno}: {phrase}", file=sys.stderr)
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
