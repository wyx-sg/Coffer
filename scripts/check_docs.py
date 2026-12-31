#!/usr/bin/env python3
"""Fast documentation drift gate: relative links, ADR integrity, and removed-term blacklist."""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SKIP_DIRS = {
    ".git",
    ".claude",
    "target",
    "node_modules",
    "backend",
    "frontend",
    "docs-site",
    "dist",
    ".venv",
    "__pycache__",
}

ADR_DIR = ROOT / "docs" / "decisions"
ADR_FILE_RE = re.compile(r"^\d{4}-[a-z0-9-]+\.md$")
REQUIRED_ADR_MARKERS = (
    re.compile(r"^\s*-\s*\*\*Status\*\*:", re.M),
    re.compile(r"^\s*-\s*\*\*Date\*\*:", re.M),
    re.compile(r"^##\s+Context\b", re.M),
    re.compile(r"^##\s+Decision\b", re.M),
    re.compile(r"^##\s+Alternatives Considered\b", re.M),
    re.compile(r"^##\s+Consequences\b", re.M),
)

LINK_RE = re.compile(r"!?\[[^\]]*\]\(([^)]+)\)")
FENCE_RE = re.compile(r"^\s*(`{3,}|~{3,})")
INLINE_CODE_RE = re.compile(r"`[^`]*`")

BLACKLIST_PATTERNS: list[tuple[str, re.Pattern[str]]] = [
    ("axrel vault push", re.compile(r"\baxrel\s+vault\s+push\b")),
    ("axrel vault pull", re.compile(r"\baxrel\s+vault\s+pull\b")),
    ("axrel vault init", re.compile(r"\baxrel\s+vault\s+init\b")),
    ("6-Tab", re.compile(r"\b6-Tab\b")),
    ("6-item", re.compile(r"\b6-item\b")),
    ("v2-blueprint.md", re.compile(r"\bv2-blueprint\.md\b")),
    ("resolve_from_channel", re.compile(r"\bresolve_from_channel\b")),
    ("axrel sync approve", re.compile(r"\baxrel\s+sync\s+approve\b")),
]


def iter_markdown_files() -> list[pathlib.Path]:
    found: list[pathlib.Path] = []

    def walk(directory: pathlib.Path) -> None:
        for entry in sorted(directory.iterdir()):
            if entry.is_dir():
                if entry.name in SKIP_DIRS:
                    continue
                walk(entry)
            elif entry.is_file() and entry.suffix == ".md":
                found.append(entry)

    walk(ROOT)
    return found


def strip_code(text: str) -> list[tuple[int, str]]:
    """Return (lineno, line) pairs outside fenced code blocks with inline code removed."""
    out: list[tuple[int, str]] = []
    in_fence = False
    fence_char = ""
    fence_len = 0
    for lineno, line in enumerate(text.splitlines(), 1):
        match = FENCE_RE.match(line)
        if match:
            marker = match.group(1)
            if not in_fence:
                in_fence = True
                fence_char = marker[0]
                fence_len = len(marker)
            elif marker[0] == fence_char and len(marker) >= fence_len:
                in_fence = False
            continue
        if in_fence:
            continue
        out.append((lineno, INLINE_CODE_RE.sub("", line)))
    return out


def check_links(md_files: list[pathlib.Path], errors: list[str]) -> int:
    checked = 0
    for path in md_files:
        rel = path.relative_to(ROOT)
        text = path.read_text(encoding="utf-8")
        for lineno, line in strip_code(text):
            for match in LINK_RE.finditer(line):
                raw_target = match.group(1).strip()
                if not raw_target:
                    continue
                if raw_target.startswith("<") and raw_target.endswith(">"):
                    raw_target = raw_target[1:-1].strip()
                # Strip optional Markdown title: (path "title")
                target = raw_target.split()[0]
                if target.startswith(("#", "http://", "https://", "mailto:", "file://")):
                    continue
                target_no_frag = target.split("#", 1)[0].split("?", 1)[0]
                if not target_no_frag:
                    continue
                checked += 1
                resolved = (path.parent / target_no_frag).resolve()
                if not resolved.exists():
                    errors.append(f"{rel}:{lineno}: broken relative link '{target}'")
    return checked


def check_adrs(errors: list[str]) -> int:
    if not ADR_DIR.is_dir():
        errors.append("missing docs/decisions/ directory")
        return 0
    index_path = ADR_DIR / "README.md"
    if not index_path.is_file():
        errors.append("missing docs/decisions/README.md index")
        return 0
    index_text = index_path.read_text(encoding="utf-8")
    adr_files = sorted(
        p for p in ADR_DIR.iterdir() if p.is_file() and p.suffix == ".md" and p.name != "README.md"
    )
    for adr in adr_files:
        rel = adr.relative_to(ROOT)
        if not ADR_FILE_RE.match(adr.name):
            errors.append(f"{rel}: ADR filename must match NNNN-short-title.md")
            continue
        if adr.name not in index_text:
            errors.append(f"docs/decisions/README.md: missing index entry for {adr.name}")
        content = adr.read_text(encoding="utf-8")
        for pat in REQUIRED_ADR_MARKERS:
            if not pat.search(content):
                errors.append(f"{rel}: missing required ADR section matching {pat.pattern}")
    return len(adr_files)


def check_blacklist(errors: list[str]) -> int:
    targets: list[pathlib.Path] = []
    for name in ("README.md", "AGENTS.md", "SECURITY.md", "RELEASING.md"):
        p = ROOT / name
        if p.is_file():
            targets.append(p)
    docs_dir = ROOT / "docs"
    if docs_dir.is_dir():
        targets.extend(sorted(docs_dir.rglob("*.md")))
    specs_dir = ROOT / "openspec" / "specs"
    if specs_dir.is_dir():
        targets.extend(sorted(specs_dir.glob("*/spec.md")))
    for path in targets:
        rel = path.relative_to(ROOT)
        text = path.read_text(encoding="utf-8")
        for lineno, line in enumerate(text.splitlines(), 1):
            for label, pat in BLACKLIST_PATTERNS:
                if pat.search(line):
                    errors.append(f"{rel}:{lineno}: forbidden stale term '{label}'")
    return len(targets)


def main() -> int:
    errors: list[str] = []
    md_files = iter_markdown_files()
    link_count = check_links(md_files, errors)
    adr_count = check_adrs(errors)
    blacklist_files = check_blacklist(errors)

    if errors:
        for err in errors:
            print(f"DOC ERROR: {err}", file=sys.stderr)
        return 1

    print(
        f"check_docs: OK ({len(md_files)} md files, {link_count} relative links, "
        f"{adr_count} ADRs, {blacklist_files} contract files)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
