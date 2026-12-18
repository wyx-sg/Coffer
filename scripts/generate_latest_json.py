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


def parse_minisign_signature(signature: str) -> dict[str, object]:
    try:
        decoded = base64.b64decode(signature, validate=True).decode("utf-8")
    except Exception as exc:  # noqa: BLE001 - report malformed signature clearly
        raise ValueError(f"updater signature is not valid base64 UTF-8: {exc}") from exc
    lines = decoded.splitlines()
    if len(lines) != 4:
        raise ValueError("updater signature must contain 4 minisign lines")
    if not lines[0].startswith("untrusted comment: "):
        raise ValueError("updater signature untrusted comment is malformed")
    if not lines[2].startswith("trusted comment: "):
        raise ValueError("updater signature trusted comment is missing")
    try:
        payload = base64.b64decode(lines[1].strip(), validate=True)
        global_signature = base64.b64decode(lines[3].strip(), validate=True)
    except Exception as exc:  # noqa: BLE001
        raise ValueError(f"updater signature payload is not valid base64: {exc}") from exc
    if len(payload) != 74:
        raise ValueError("updater signature payload must be 74 bytes")
    if payload[:2] not in (b"Ed", b"ED"):
        raise ValueError("updater signature algorithm is unsupported")
    if len(global_signature) != 64:
        raise ValueError("updater signature global signature must be 64 bytes")
    return {
        "key_id": payload[2:10],
        "algorithm": payload[:2],
        "signature": payload[10:74],
        "trusted_comment": lines[2][len("trusted comment: ") :],
        "global_signature": global_signature,
    }


def trusted_comment_version(trusted_comment: str) -> str | None:
    versions = [
        field[len("version:") :]
        for field in trusted_comment.split("\t")
        if field.startswith("version:")
    ]
    if len(versions) != 1:
        return None
    return versions[0]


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
        parsed = parse_minisign_signature(signature)
    except ValueError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    signed_version = trusted_comment_version(str(parsed["trusted_comment"]))
    if signed_version != version:
        print(
            "error: signature trusted comment does not record the exact release version "
            f"version:{version}; sign with `cargo tauri signer sign --app-version <version>`",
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
