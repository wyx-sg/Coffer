#!/usr/bin/env python3
"""Verify published GitHub Release assets for the Apple Silicon macOS release."""

from __future__ import annotations

import argparse
import base64
import datetime as dt
import hashlib
import json
import os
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
    parser.add_argument("--repo", default="wyx-sg/Axrel", help="GitHub repository owner/name")
    parser.add_argument("--release-dir", help="Verify assets already downloaded into this directory")
    parser.add_argument("--team-id", help="Apple Developer Team ID for codesign/notarization checks")
    parser.add_argument(
        "--pubkey",
        help="Base64 minisign updater public key (defaults to AXREL_UPDATER_PUBKEY)",
    )
    parser.add_argument(
        "--skip-macos-verify",
        action="store_true",
        help="Skip macOS unzip/codesign/notarization/binary checks (for offline manifest/hash validation)",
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


# --- Minimal Ed25519 verification (RFC 8032) so this script needs no third-party crypto package. ---
_ED_P = 2**255 - 19
_ED_L = 2**252 + 27742317777372353535851937790883648493
_ED_D = (-121665 * pow(121666, _ED_P - 2, _ED_P)) % _ED_P
_ED_I = pow(2, (_ED_P - 1) // 4, _ED_P)


def _ed_xrecover(y: int) -> int | None:
    xx = ((y * y - 1) * pow((_ED_D * y * y + 1) % _ED_P, _ED_P - 2, _ED_P)) % _ED_P
    x = pow(xx, (_ED_P + 3) // 8, _ED_P)
    if (x * x - xx) % _ED_P != 0:
        x = (x * _ED_I) % _ED_P
    if (x * x - xx) % _ED_P != 0:
        return None
    if x % 2 != 0:
        x = _ED_P - x
    return x


_ED_BY = (4 * pow(5, _ED_P - 2, _ED_P)) % _ED_P
_ED_BX = _ed_xrecover(_ED_BY)
_ED_B = (_ED_BX, _ED_BY, 1, (_ED_BX * _ED_BY) % _ED_P)


def _ed_add(p: tuple[int, int, int, int], q: tuple[int, int, int, int]) -> tuple[int, int, int, int]:
    x1, y1, z1, t1 = p
    x2, y2, z2, t2 = q
    a = ((y1 - x1) * (y2 - x2)) % _ED_P
    b = ((y1 + x1) * (y2 + x2)) % _ED_P
    c = (2 * _ED_D * t1 * t2) % _ED_P
    d = (2 * z1 * z2) % _ED_P
    e = (b - a) % _ED_P
    f = (d - c) % _ED_P
    g = (d + c) % _ED_P
    h = (b + a) % _ED_P
    return ((e * f) % _ED_P, (g * h) % _ED_P, (f * g) % _ED_P, (e * h) % _ED_P)


def _ed_scalarmult(p: tuple[int, int, int, int], scalar: int) -> tuple[int, int, int, int]:
    result = (0, 1, 1, 0)
    addend = p
    while scalar > 0:
        if scalar & 1:
            result = _ed_add(result, addend)
        addend = _ed_add(addend, addend)
        scalar >>= 1
    return result


def _ed_decode_point(raw: bytes) -> tuple[int, int, int, int] | None:
    if len(raw) != 32:
        return None
    y = int.from_bytes(raw, "little") & ((1 << 255) - 1)
    if y >= _ED_P:
        return None
    sign = (raw[31] >> 7) & 1
    x = _ed_xrecover(y)
    if x is None:
        return None
    if (x & 1) != sign:
        x = _ED_P - x
    if x == 0 and sign:
        return None
    return (x, y, 1, (x * y) % _ED_P)


def _ed_equal(p: tuple[int, int, int, int], q: tuple[int, int, int, int]) -> bool:
    return (
        (p[0] * q[2] - q[0] * p[2]) % _ED_P == 0
        and (p[1] * q[2] - q[1] * p[2]) % _ED_P == 0
    )


def _ed25519_verify_stream(
    public_key: bytes, signature: bytes, update_message_hash: object
) -> bool:
    if len(public_key) != 32 or len(signature) != 64:
        return False
    a_point = _ed_decode_point(public_key)
    r_point = _ed_decode_point(signature[:32])
    if a_point is None or r_point is None:
        return False
    s = int.from_bytes(signature[32:], "little")
    if s >= _ED_L:
        return False
    hasher = hashlib.sha512()
    hasher.update(signature[:32])
    hasher.update(public_key)
    update_message_hash(hasher)  # type: ignore[operator]
    h = int.from_bytes(hasher.digest(), "little") % _ED_L
    lhs = _ed_scalarmult(_ED_B, s)
    rhs = _ed_add(r_point, _ed_scalarmult(a_point, h))
    return _ed_equal(lhs, rhs)


def ed25519_verify(public_key: bytes, signature: bytes, message: bytes) -> bool:
    return _ed25519_verify_stream(public_key, signature, lambda h: h.update(message))


def ed25519_verify_file(
    public_key: bytes, signature: bytes, path: pathlib.Path, prehashed: bool
) -> bool:
    def update(hasher: object) -> None:
        if prehashed:
            digest = hashlib.blake2b(digest_size=64)
            with path.open("rb") as handle:
                for chunk in iter(lambda: handle.read(1024 * 1024), b""):
                    digest.update(chunk)
            hasher.update(digest.digest())  # type: ignore[attr-defined]
        else:
            with path.open("rb") as handle:
                for chunk in iter(lambda: handle.read(1024 * 1024), b""):
                    hasher.update(chunk)  # type: ignore[attr-defined]

    return _ed25519_verify_stream(public_key, signature, update)


def parse_minisign_signature(signature_b64: str) -> dict[str, object]:
    try:
        decoded = base64.b64decode(signature_b64.strip(), validate=True).decode("utf-8")
    except Exception as exc:  # noqa: BLE001
        raise ValueError(f"latest.json signature is not valid base64 UTF-8: {exc}") from exc
    lines = decoded.splitlines()
    if len(lines) != 4:
        raise ValueError("latest.json signature must contain 4 minisign lines")
    if not lines[0].startswith("untrusted comment: "):
        raise ValueError("latest.json signature untrusted comment is malformed")
    if not lines[2].startswith("trusted comment: "):
        raise ValueError("latest.json signature trusted comment is missing")
    try:
        payload = base64.b64decode(lines[1].strip(), validate=True)
        global_signature = base64.b64decode(lines[3].strip(), validate=True)
    except Exception as exc:  # noqa: BLE001
        raise ValueError(f"latest.json signature payload is not valid base64: {exc}") from exc
    if len(payload) != 74:
        raise ValueError("latest.json signature payload must be 74 bytes")
    if payload[:2] not in (b"Ed", b"ED"):
        raise ValueError("latest.json signature algorithm is unsupported")
    if len(global_signature) != 64:
        raise ValueError("latest.json signature global signature must be 64 bytes")
    trusted_comment = lines[2][len("trusted comment: ") :]
    versions = [
        field[len("version:") :]
        for field in trusted_comment.split("\t")
        if field.startswith("version:")
    ]
    if len(versions) != 1 or not versions[0]:
        raise ValueError("latest.json signature trusted comment must carry one exact version token")
    return {
        "key_id": payload[2:10],
        "algorithm": payload[:2],
        "signature": payload[10:74],
        "trusted_comment": trusted_comment,
        "trusted_version": versions[0],
        "global_signature": global_signature,
    }


def decode_minisign_pubkey(pubkey_b64: str) -> tuple[bytes, bytes]:
    try:
        raw = base64.b64decode(pubkey_b64.strip(), validate=True)
    except Exception as exc:  # noqa: BLE001
        raise ValueError(f"updater public key is not valid base64: {exc}") from exc
    if len(raw) != 42:
        try:
            text = raw.decode("utf-8")
        except UnicodeDecodeError as exc:
            raise ValueError("updater public key must be 42 bytes or a minisign key file") from exc
        key_line = next(
            (
                line.strip()
                for line in text.splitlines()
                if line.strip() and not line.strip().startswith("untrusted comment: ")
            ),
            "",
        )
        if not key_line:
            raise ValueError("updater public key has no key line")
        raw = base64.b64decode(key_line, validate=True)
    if len(raw) != 42:
        raise ValueError("updater public key must be 42 bytes")
    if raw[:2] not in (b"Ed", b"ED"):
        raise ValueError("updater public key algorithm is unsupported")
    return raw[2:10], raw[10:42]


def expected_names(version: str) -> dict[str, str]:
    return {
        "dmg": f"Axrel_{version}_{TARGET}.dmg",
        "zip": f"Axrel_{version}_{TARGET}.zip",
        "updater": f"Axrel_{version}_{TARGET}.app.tar.gz",
        "cli": f"axrel_{version}_{TARGET}.tar.gz",
        "latest": "latest.json",
        "cli_manifest": "cli-artifacts.json",
        "cask": "axrel.rb",
        "sbom_rust": f"axrel_{version}_sbom-rust.cdx.json",
        "sbom_ui": f"axrel_{version}_sbom-ui.cdx.json",
    }


def require_asset(directory: pathlib.Path, name: str) -> pathlib.Path:
    path = directory / name
    if not path.is_file() or path.stat().st_size == 0:
        fail(f"missing or empty asset: {name}")
    return path


def validate_latest(path: pathlib.Path, version: str, tag: str, updater_name: str) -> dict[str, object]:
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
        parsed = parse_minisign_signature(signature)
    except ValueError as exc:
        fail(str(exc))
    if parsed["trusted_version"] != version:
        fail("latest.json signature does not bind the announced release version")
    return parsed


def validate_updater_signature(
    updater_path: pathlib.Path,
    parsed: dict[str, object],
    pubkey_b64: str,
    require_pubkey: bool = True,
) -> None:
    if not pubkey_b64.strip():
        if require_pubkey:
            fail("AXREL_UPDATER_PUBKEY is required unless --skip-macos-verify is set")
        return
    try:
        key_id, public_key = decode_minisign_pubkey(pubkey_b64)
    except ValueError as exc:
        fail(str(exc))
    if key_id != parsed["key_id"]:
        fail("updater signature key id does not match AXREL_UPDATER_PUBKEY")
    signature = bytes(parsed["signature"])
    trusted_comment = str(parsed["trusted_comment"])
    global_message = signature + trusted_comment.encode("utf-8")
    if not ed25519_verify(public_key, bytes(parsed["global_signature"]), global_message):
        fail("updater minisign global signature over trusted comment is invalid")
    prehashed = parsed["algorithm"] == b"ED"
    if not ed25519_verify_file(public_key, signature, updater_path, prehashed):
        fail("updater archive Ed25519 signature is invalid")


def validate_cli_manifest(
    path: pathlib.Path,
    version: str,
    cli_name: str,
    cli_tar: pathlib.Path,
    verify_macos: bool = False,
    team_id: str = "",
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
    if item.get("binaries") != ["axrel", "axrel-proxy"]:
        fail("cli-artifacts.json binaries must be axrel and axrel-proxy")
    try:
        with tarfile.open(cli_tar, "r:gz") as archive:
            members = {pathlib.PurePosixPath(m.name).name: m for m in archive.getmembers() if m.isfile()}
    except tarfile.TarError as exc:
        fail(f"CLI tarball is invalid: {exc}")
    for binary in ("axrel", "axrel-proxy"):
        member = members.get(binary)
        if member is None:
            fail(f"CLI tarball is missing {binary}")
        if member.mode & 0o111 == 0:
            fail(f"CLI tarball binary is not executable: {binary}")
    if verify_macos:
        validate_macos_cli_binaries(cli_tar, team_id)


def validate_macos_cli_binaries(cli_tar: pathlib.Path, team_id: str = "") -> None:
    with tempfile.TemporaryDirectory(prefix="axrel-cli-verify-") as tmp:
        with tarfile.open(cli_tar, "r:gz") as archive:
            members = {pathlib.PurePosixPath(m.name).name: m for m in archive.getmembers() if m.isfile()}
            for binary in ("axrel", "axrel-proxy"):
                member = members.get(binary)
                if member is None:
                    fail(f"CLI tarball is missing {binary}")
                extracted = archive.extractfile(member)
                if extracted is None:
                    fail(f"CLI tarball entry is not readable: {binary}")
                target = pathlib.Path(tmp) / binary
                target.write_bytes(extracted.read())
                target.chmod(0o755)
                lipo = subprocess.run(
                    ["lipo", "-archs", str(target)], check=True, capture_output=True, text=True
                )
                if "arm64" not in lipo.stdout.split():
                    fail(f"CLI binary is not arm64: {binary} ({lipo.stdout.strip()})")
                otool = subprocess.run(
                    ["otool", "-L", str(target)], check=True, capture_output=True, text=True
                )
                if "Security.framework" in otool.stdout:
                    fail(f"CLI binary must not link Security.framework: {binary}")
                load_cmds = subprocess.run(
                    ["otool", "-l", str(target)], check=True, capture_output=True, text=True
                )
                minos_match = re.search(r"cmd LC_BUILD_VERSION[\s\S]*?\bminos\s+([0-9.]+)", load_cmds.stdout)
                if not minos_match:
                    fail(f"CLI binary is missing LC_BUILD_VERSION minos: {binary}")
                minos_ver = tuple(int(p) for p in minos_match.group(1).split("."))
                if minos_ver > (13, 0):
                    fail(f"CLI binary {binary} minos {minos_match.group(1)} exceeds 13.0")
                ent = subprocess.run(
                    ["codesign", "-d", "--entitlements", ":-", str(target)],
                    check=False,
                    capture_output=True,
                    text=True,
                )
                if "keychain-access-groups" in (ent.stdout + ent.stderr):
                    fail(f"CLI binary must not carry keychain-access-groups entitlement: {binary}")
                subprocess.run(
                    ["codesign", "--verify", "--strict", "--verbose=2", str(target)],
                    check=True,
                )
                if team_id:
                    info = subprocess.run(
                        ["codesign", "-dv", "--verbose=4", str(target)],
                        check=True,
                        capture_output=True,
                        text=True,
                    )
                    combined = info.stdout + "\n" + info.stderr
                    if f"TeamIdentifier={team_id}" not in combined:
                        fail(f"CLI binary {binary} TeamIdentifier does not match {team_id}")
                    if "Authority=Developer ID Application" not in combined:
                        fail(f"CLI binary {binary} missing Developer ID Application authority")


def validate_cask(path: pathlib.Path, version: str, dmg: pathlib.Path) -> None:
    text = path.read_text(encoding="utf-8")
    version_match = re.search(r'version\s+"([^"]+)"', text)
    if not version_match or version_match.group(1) != version:
        fail("axrel.rb version does not match")
    sha_match = re.search(r'sha256\s+"([0-9a-f]{64})"', text)
    if not sha_match:
        fail("axrel.rb is missing a rendered sha256")
    if sha_match.group(1) != sha256_file(dmg):
        fail("axrel.rb sha256 does not match the DMG")
    if "depends_on arch: :arm64" not in text:
        fail("axrel.rb is missing depends_on arch: :arm64")
    if f"Axrel_#{{version}}_{TARGET}.dmg" not in text:
        fail("axrel.rb url does not target the Apple Silicon DMG")
    if re.search(r"x86_64|linux|Linux", text):
        fail("axrel.rb references an unsupported platform")


def validate_updater_archive(path: pathlib.Path) -> None:
    try:
        with tarfile.open(path, "r:gz") as archive:
            names = {m.name.lstrip("./") for m in archive.getmembers()}
    except tarfile.TarError as exc:
        fail(f"updater archive is invalid: {exc}")
    required = {
        "Axrel.app/Contents/Info.plist",
        "Axrel.app/Contents/MacOS/Axrel",
        "Axrel.app/Contents/MacOS/axrel",
        "Axrel.app/Contents/MacOS/axrel-proxy",
    }
    if not any(name.startswith("Axrel.app/") for name in names):
        fail("updater archive must contain Axrel.app at the archive root")
    for required_name in required:
        if required_name not in names:
            fail(f"updater archive is missing {required_name}")


def validate_macos_assets(
    zip_path: pathlib.Path, dmg_path: pathlib.Path, updater_path: pathlib.Path, team_id: str
) -> None:
    if not team_id:
        fail("--team-id is required unless --skip-macos-verify is set")
    with tempfile.TemporaryDirectory(prefix="axrel-release-verify-") as tmp:
        tmp_path = pathlib.Path(tmp)
        zip_dir = tmp_path / "zip"
        zip_dir.mkdir()
        subprocess.run(["ditto", "-x", "-k", str(zip_path), str(zip_dir)], check=True)
        apps = sorted(zip_dir.rglob("Axrel.app"))
        if len(apps) != 1:
            fail("ZIP must contain exactly one Axrel.app")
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
        apps = sorted(update_dir.rglob("Axrel.app"))
        if len(apps) != 1:
            fail("updater archive must contain exactly one Axrel.app")
        update_app = apps[0]
        subprocess.run(["codesign", "--verify", "--deep", "--strict", "--verbose=2", str(update_app)], check=True)
        for rel in ("Contents/MacOS/Axrel", "Contents/MacOS/axrel", "Contents/MacOS/axrel-proxy"):
            if sha256_file(zip_app / rel) != sha256_file(update_app / rel):
                fail(f"updater archive binary differs from DMG/ZIP build: {rel}")


def main() -> int:
    args = parse_args()
    version = args.version.strip()
    tag = args.tag or f"v{version}"
    names = expected_names(version)
    if args.dry_run:
        print(f"+ gh release download {tag} --repo {args.repo} --dir <temp-dir>")
        for key in ("dmg", "zip", "updater", "latest", "cli", "cli_manifest", "cask", "sbom_rust", "sbom_ui"):
            print(f"verify {names[key]}")
        print("release verification dry-run complete")
        return 0

    pubkey = (args.pubkey or os.environ.get("AXREL_UPDATER_PUBKEY") or "").strip()
    verify_macos = sys.platform == "darwin" and not args.skip_macos_verify
    temp_ctx = None
    if args.release_dir:
        directory = pathlib.Path(args.release_dir)
    else:
        if not subprocess.run(["sh", "-c", "command -v gh"], capture_output=True).returncode == 0:
            fail("gh CLI is required to download release assets")
        temp_ctx = tempfile.TemporaryDirectory(prefix="axrel-release-assets-")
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
        parsed_signature = validate_latest(latest, version, tag, names["updater"])
        validate_updater_signature(
            updater,
            parsed_signature,
            pubkey,
            require_pubkey=not args.skip_macos_verify,
        )
        validate_cli_manifest(
            cli_manifest,
            version,
            names["cli"],
            cli_tar,
            verify_macos=verify_macos,
            team_id=args.team_id or "",
        )
        validate_cask(cask, version, dmg)
        validate_updater_archive(updater)
        for sbom_key in ("sbom_rust", "sbom_ui"):
            sbom_path = require_asset(directory, names[sbom_key])
            doc = json.loads(sbom_path.read_text(encoding="utf-8"))
            if doc.get("bomFormat") != "CycloneDX" or not doc.get("components"):
                fail(f"invalid CycloneDX SBOM: {names[sbom_key]}")
        if not args.skip_macos_verify:
            validate_macos_assets(zip_path, dmg, updater, args.team_id or "")
            if not args.release_dir:
                for attested in (dmg, zip_path, updater, cli_tar):
                    subprocess.run(
                        ["gh", "attestation", "verify", str(attested), "--repo", args.repo],
                        check=True,
                    )
    finally:
        if temp_ctx is not None:
            temp_ctx.cleanup()
    print(f"published release verification passed for {tag}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
