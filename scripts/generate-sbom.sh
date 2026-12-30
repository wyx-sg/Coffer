#!/usr/bin/env bash
# Generate CycloneDX 1.5 JSON SBOMs for Rust workspace (cargo-cyclonedx or Cargo.lock fallback)
# and Desktop UI (package-lock.json).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION=""
DIST="$ROOT/dist"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version) VERSION="${2:-}"; shift 2 ;;
    --dist) DIST="${2:-}"; shift 2 ;;
    *)
      echo "usage: scripts/generate-sbom.sh --version <ver> [--dist <dir>]" >&2
      exit 2
      ;;
  esac
done

if [[ -z "$VERSION" ]]; then
  VERSION="$(awk '/^\[workspace.package\]/{f=1} f && /^version = / {gsub(/"/,"",$3); print $3; exit}' Cargo.toml)"
fi
if [[ -z "$VERSION" ]]; then
  echo "could not determine release version" >&2
  exit 1
fi

mkdir -p "$DIST"
RUST_SBOM="$DIST/axrel_${VERSION}_sbom-rust.cdx.json"
UI_SBOM="$DIST/axrel_${VERSION}_sbom-ui.cdx.json"

# Deterministic CycloneDX 1.5 JSON generator for Rust (Cargo.lock) and UI (package-lock.json).
python3 - "$VERSION" "$RUST_SBOM" "$UI_SBOM" <<'PY'
import base64
import datetime
import json
import os
import pathlib
import sys
import tomllib
import uuid

version, rust_out, ui_out = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3])
source_epoch = os.environ.get("SOURCE_DATE_EPOCH", "").strip()
if source_epoch.isdigit():
    now_dt = datetime.datetime.fromtimestamp(int(source_epoch), tz=datetime.timezone.utc)
else:
    now_dt = datetime.datetime.now(datetime.timezone.utc)
now_iso = now_dt.strftime("%Y-%m-%dT%H:%M:%SZ")


def make_bom(component_name: str, components: list[dict]) -> dict:
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{uuid.uuid5(uuid.NAMESPACE_URL, f'axrel:{component_name}:{version}')}",
        "version": 1,
        "metadata": {
            "timestamp": now_iso,
            "component": {
                "type": "application",
                "name": component_name,
                "version": version,
                "licenses": [{"license": {"id": "MIT"}}],
            },
        },
        "components": components,
    }


def sri_to_cdx_hash(integrity: str) -> dict | None:
    if "-" not in integrity:
        return None
    alg, digest_b64 = integrity.split("-", 1)
    alg_map = {"sha512": "SHA-512", "sha384": "SHA-384", "sha256": "SHA-256"}
    cdx_alg = alg_map.get(alg.lower())
    if not cdx_alg:
        return None
    try:
        content = base64.b64decode(digest_b64).hex()
    except Exception:
        return None
    return {"alg": cdx_alg, "content": content}


lock = tomllib.loads(pathlib.Path("Cargo.lock").read_text(encoding="utf-8"))
rust_components = []
seen = set()
for pkg in lock.get("package", []):
    name = pkg.get("name", "")
    ver = pkg.get("version", "")
    if not name or not ver or (name, ver) in seen:
        continue
    seen.add((name, ver))
    entry = {
        "type": "library",
        "name": name,
        "version": ver,
        "purl": f"pkg:cargo/{name}@{ver}",
    }
    if pkg.get("checksum"):
        entry["hashes"] = [{"alg": "SHA-256", "content": pkg["checksum"]}]
    rust_components.append(entry)
rust_components.sort(key=lambda c: (c["name"], c["version"]))
rust_out.write_text(
    json.dumps(make_bom("axrel-rust", rust_components), indent=2) + "\n",
    encoding="utf-8",
)

pkg_lock = pathlib.Path("crates/axrel-desktop/ui/package-lock.json")
ui_components = []
if pkg_lock.is_file():
    data = json.loads(pkg_lock.read_text(encoding="utf-8"))
    seen_ui = set()
    for pkg_path, info in sorted((data.get("packages") or {}).items()):
        if not pkg_path or not isinstance(info, dict):
            continue
        name = info.get("name") or pkg_path.split("node_modules/")[-1]
        ver = info.get("version", "")
        if not name or not ver or (name, ver) in seen_ui:
            continue
        seen_ui.add((name, ver))
        entry = {
            "type": "library",
            "name": name,
            "version": ver,
            "scope": "excluded" if info.get("dev") else "required",
            "purl": f"pkg:npm/{name.replace('@', '%40')}@{ver}",
        }
        if info.get("license"):
            lic = str(info["license"]).strip()
            if any(tok in lic for tok in (" ", "(", ")")):
                entry["licenses"] = [{"expression": lic}]
            else:
                entry["licenses"] = [{"license": {"id": lic}}]
        if isinstance(info.get("integrity"), str):
            cdx_hash = sri_to_cdx_hash(info["integrity"])
            if cdx_hash:
                entry["hashes"] = [cdx_hash]
        ui_components.append(entry)
ui_components.sort(key=lambda c: (c["name"], c["version"]))
ui_out.write_text(
    json.dumps(make_bom("axrel-desktop-ui", ui_components), indent=2) + "\n",
    encoding="utf-8",
)
print(f"SBOM generated: {rust_out} ({len(rust_components)} crates), {ui_out} ({len(ui_components)} npm packages)")
PY
