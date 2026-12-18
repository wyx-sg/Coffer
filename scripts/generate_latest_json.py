#!/usr/bin/env python3
"""Generate the Tauri updater latest.json for the Apple Silicon macOS release."""

from __future__ import annotations

import argparse
import base64
import datetime as dt
import json
import pathlib
import sys


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True, help="Release version, without leading v")
    parser.add_argument("--signature-file", help="Path to the .sig file produced by `cargo tauri signer sign`")
    parser.add_argument("--signature", help="Raw signature string (alternative to --signature-file)")
    parser.add_argument("--archive", required=True, help="Updater archive asset filename")
    parser.add_argument("--url", required=True, help="HTTPS download URL for the updater archive")
    parser.add_argument("--notes", default="", help="Release notes")
    parser.add_argument("--notes-file", help="Read release notes from this file")
    parser.add_argument("--pub-date", help="RFC3339 publish time (default: current UTC time)")
    parser.add_argument("--output", required=True, help="Output latest.json path")
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    version = args.version.strip()
    if not version or any(ch in version for ch in "\t\r\n"):
        print("error: invalid version", file=sys.stderr)
        return 2

    if args.signature_file:
        signature = pathlib.Path(args.signature_file).read_text(encoding="utf-8").strip()
    elif args.signature:
        signature = args.signature.strip()
    else:
        print("error: --signature-file or --signature is required", file=sys.stderr)
        return 2
    if not signature:
        print("error: updater signature is empty", file=sys.stderr)
        return 2
    try:
        decoded = base64.b64decode(signature, validate=True).decode("utf-8", errors="replace")
    except Exception as exc:  # noqa: BLE001 - report malformed signature clearly
        print(f"error: updater signature is not valid base64: {exc}", file=sys.stderr)
        return 2
    if f"version:{version}" not in decoded:
        print(
            "error: signature trusted comment does not record the release version; "
            "sign with `cargo tauri signer sign --app-version <version>`",
            file=sys.stderr,
        )
        return 2

    if args.notes_file:
        notes = pathlib.Path(args.notes_file).read_text(encoding="utf-8")
    else:
        notes = args.notes
    pub_date = args.pub_date or dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    archive = args.archive.strip()
    if not archive or "/" in archive:
        print("error: --archive must be a filename", file=sys.stderr)
        return 2
    if not args.url.startswith("https://") or args.url.rsplit("/", 1)[-1] != archive:
        print("error: --url must be an https URL ending with the archive filename", file=sys.stderr)
        return 2

    manifest = {
        "version": version,
        "notes": notes,
        "pub_date": pub_date,
        "platforms": {
            "darwin-aarch64": {
                "signature": signature,
                "url": args.url,
            }
        },
    }
    output = pathlib.Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(f"wrote updater manifest: {output}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
