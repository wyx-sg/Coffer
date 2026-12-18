#!/usr/bin/env python3
"""Verify published GitHub Release assets for the Apple Silicon macOS release."""

from __future__ import annotations

import argparse
import base64
import datetime as dt
import hashlib
import json
import pathlib
import re
import subprocess
import sys
import tarfile
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = "aarch64-apple-darwin"


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True, help="Release version, without leading v")
    parser.add_argument("--tag", help="Release tag (default: vVERSION)")
    parser.add_argument("--repo", default="wyx-sg/Coffer", help="GitHub repository owner/name")
    parser.add_argument("--release-dir", help="Verify assets already downloaded into this directory")
    parser.add_argument("--team-id", help="Apple Developer Team ID for codesign/notarization checks")
    parser.add_argument(
        "--skip-macos-verify",
        action="store_true",
        help="Skip macOS unzip/codesign/notarization checks (for offline manifest/hash validation)",
    )
    parser.add_argument("--dry-run", action="store_true", help="Print what would be downloaded and verified")
    return parser.parse_args()


def fail(message: str) -> None:
    print(f"release verification FAILED: {message}", file=sys.stderr)
    raise SystemExit(1)


def sha256_file(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def expected_names(version: str) -> dict[str, str]:
    return {
        "dmg": f"Coffer_{version}_{TARGET}.dmg",
        "zip": f"Coffer_{version}_{TARGET}.zip",
        "updater": f"Coffer_{version}_{TARGET}.app.tar.gz",
        "cli": f"coffer_{version}_{TARGET}.tar.gz",
        "latest": "latest.json",
        "cli_manifest": "cli-artifacts.json",
        "cask": "coffer.rb",
    }


def require_asset(directory: pathlib.Path, name: str) -> pathlib.Path:
    path = directory / name
    if not path.is_file() or path.stat().st_size == 0:
        fail(f"missing or empty asset: {name}")
    return path


def validate_latest(path: pathlib.Path, version: str, tag: str, updater_name: str) -> None:
    try:
        manifest = json.loads(path.read_text(encoding="utf-8"))
    except Exception as exc:  # noqa: BLE001
        fail(f"latest.json is not valid JSON: {exc}")
    if manifest.get("version") != version:
        fail(f"latest.json version {manifest.get('version')!r} != {version!r}")
    pub_date = manifest.get("pub_date")
    if not isinstance(pub_date, str):
        fail("latest.json pub_date is missing")
    try:
        dt.datetime.fromisoformat(pub_date.replace("Z", "+00:00"))
    except ValueError:
        fail(f"latest.json pub_date is not RFC3339: {pub_date!r}")
    platforms = manifest.get("platforms")
    if not isinstance(platforms, dict) or set(platforms) != {"darwin-aarch64"}:
        fail("latest.json platforms must contain exactly darwin-aarch64")
    entry = platforms["darwin-aarch64"]
    if not isinstance(entry, dict):
        fail("latest.json darwin-aarch64 entry must be an object")
    signature = entry.get("signature")
    url = entry.get("url")
    if not isinstance(signature, str) or not signature.strip():
        fail("latest.json signature is empty")
    if not isinstance(url, str) or not url.startswith("https://") or not url.endswith("/" + updater_name):
        fail("latest.json url must be an https URL ending with the updater archive filename")
    if f"/{tag}/" not in url:
        fail(f"latest.json url does not reference release tag {tag}")
    try:
        decoded = base64.b64decode(signature, validate=True).decode("utf-8", errors="replace")
    except Exception as exc:  # noqa: BLE001
        fail(f"latest.json signature is not valid base64: {exc}")
    if f"version:{version}" not in decoded:
        fail("latest.json signature does not bind the announced release version")


def validate_cli_manifest(
    path: pathlib.Path, version: str, cli_name: str, cli_tar: pathlib.Path
) -> None:
    try:
        manifest = json.loads(path.read_text(encoding="utf-8"))
    except Exception as exc:  # noqa: BLE001
        fail(f"cli-artifacts.json is not valid JSON: {exc}")
    if manifest.get("version") != version:
        fail("cli-artifacts.json version does not match")
    artifacts = manifest.get("artifacts")
    if not isinstance(artifacts, list) or len(artifacts) != 1:
        fail("cli-artifacts.json must contain exactly one Apple Silicon artifact")
    item = artifacts[0]
    if item.get("target") != TARGET or item.get("asset") != cli_name:
        fail("cli-artifacts.json target/asset must match aarch64-apple-darwin")
    if item.get("sha256") != sha256_file(cli_tar):
        fail("cli-artifacts.json sha256 does not match the CLI tarball")
    if item.get("binaries") != ["coffer", "coffer-proxy"]:
        fail("cli-artifacts.json binaries must be coffer and coffer-proxy")
    try:
        with tarfile.open(cli_tar, "r:gz") as archive:
            members = {pathlib.PurePosixPath(m.name).name: m for m in archive.getmembers() if m.isfile()}
    except tarfile.TarError as exc:
        fail(f"CLI tarball is invalid: {exc}")
    for binary in ("coffer", "coffer-proxy"):
        member = members.get(binary)
        if member is None:
            fail(f"CLI tarball is missing {binary}")
        if member.mode & 0o111 == 0:
            fail(f"CLI tarball binary is not executable: {binary}")


def validate_cask(path: pathlib.Path, version: str, dmg: pathlib.Path) -> None:
    text = path.read_text(encoding="utf-8")
    version_match = re.search(r'version\s+"([^"]+)"', text)
    if not version_match or version_match.group(1) != version:
        fail("coffer.rb version does not match")
    sha_match = re.search(r'sha256\s+"([0-9a-f]{64})"', text)
    if not sha_match:
        fail("coffer.rb is missing a rendered sha256")
    if sha_match.group(1) != sha256_file(dmg):
        fail("coffer.rb sha256 does not match the DMG")
    if "depends_on arch: :arm64" not in text:
        fail("coffer.rb is missing depends_on arch: :arm64")
    if f"Coffer_#{{version}}_{TARGET}.dmg" not in text:
        fail("coffer.rb url does not target the Apple Silicon DMG")
    if re.search(r"x86_64|linux|Linux", text):
        fail("coffer.rb references an unsupported platform")


def validate_updater_archive(path: pathlib.Path) -> None:
    try:
        with tarfile.open(path, "r:gz") as archive:
            names = {m.name.lstrip("./") for m in archive.getmembers()}
    except tarfile.TarError as exc:
        fail(f"updater archive is invalid: {exc}")
    required = {
        "Coffer.app/Contents/Info.plist",
        "Coffer.app/Contents/MacOS/Coffer",
        "Coffer.app/Contents/MacOS/coffer-proxy",
    }
    if not any(name.startswith("Coffer.app/") for name in names):
        fail("updater archive must contain Coffer.app at the archive root")
    for required_name in required:
        if required_name not in names:
            fail(f"updater archive is missing {required_name}")


def validate_macos_assets(
    zip_path: pathlib.Path, dmg_path: pathlib.Path, updater_path: pathlib.Path, team_id: str
) -> None:
    if not team_id:
        fail("--team-id is required unless --skip-macos-verify is set")
    with tempfile.TemporaryDirectory(prefix="coffer-release-verify-") as tmp:
        tmp_path = pathlib.Path(tmp)
        zip_dir = tmp_path / "zip"
        zip_dir.mkdir()
        subprocess.run(["ditto", "-x", "-k", str(zip_path), str(zip_dir)], check=True)
        apps = sorted(zip_dir.rglob("Coffer.app"))
        if len(apps) != 1:
            fail("ZIP must contain exactly one Coffer.app")
        zip_app = apps[0]
        subprocess.run(
            [
                str(ROOT / "scripts" / "verify-macos-release.sh"),
                "--app",
                str(zip_app),
                "--dmg",
                str(dmg_path),
                "--team-id",
                team_id,
            ],
            check=True,
        )
        update_dir = tmp_path / "updater"
        update_dir.mkdir()
        subprocess.run(["tar", "-xzf", str(updater_path), "-C", str(update_dir)], check=True)
        apps = sorted(update_dir.rglob("Coffer.app"))
        if len(apps) != 1:
            fail("updater archive must contain exactly one Coffer.app")
        update_app = apps[0]
        subprocess.run(["codesign", "--verify", "--deep", "--strict", "--verbose=2", str(update_app)], check=True)
        for rel in ("Contents/MacOS/Coffer", "Contents/MacOS/coffer", "Contents/MacOS/coffer-proxy"):
            if sha256_file(zip_app / rel) != sha256_file(update_app / rel):
                fail(f"updater archive binary differs from DMG/ZIP build: {rel}")


def main() -> int:
    args = parse_args()
    version = args.version.strip()
    tag = args.tag or f"v{version}"
    names = expected_names(version)
    if args.dry_run:
        print(f"+ gh release download {tag} --repo {args.repo} --dir <temp-dir>")
        for key in ("dmg", "zip", "updater", "latest", "cli", "cli_manifest", "cask"):
            print(f"verify {names[key]}")
        print("release verification dry-run complete")
        return 0

    temp_ctx = None
    if args.release_dir:
        directory = pathlib.Path(args.release_dir)
    else:
        if not subprocess.run(["sh", "-c", "command -v gh"], capture_output=True).returncode == 0:
            fail("gh CLI is required to download release assets")
        temp_ctx = tempfile.TemporaryDirectory(prefix="coffer-release-assets-")
        directory = pathlib.Path(temp_ctx.name)
        subprocess.run(
            ["gh", "release", "download", tag, "--repo", args.repo, "--dir", str(directory), "--clobber"],
            check=True,
        )
    try:
        dmg = require_asset(directory, names["dmg"])
        zip_path = require_asset(directory, names["zip"])
        updater = require_asset(directory, names["updater"])
        latest = require_asset(directory, names["latest"])
        cli_tar = require_asset(directory, names["cli"])
        cli_manifest = require_asset(directory, names["cli_manifest"])
        cask = require_asset(directory, names["cask"])
        validate_latest(latest, version, tag, names["updater"])
        validate_cli_manifest(cli_manifest, version, names["cli"], cli_tar)
        validate_cask(cask, version, dmg)
        validate_updater_archive(updater)
        if not args.skip_macos_verify:
            validate_macos_assets(zip_path, dmg, updater, args.team_id or "")
    finally:
        if temp_ctx is not None:
            temp_ctx.cleanup()
    print(f"published release verification passed for {tag}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
