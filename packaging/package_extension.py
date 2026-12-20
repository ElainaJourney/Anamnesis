#!/usr/bin/env python3
"""
package_extension.py — Build release-ready Firefox AMO and Chromium MV3 ZIP bundles from `extension/`.

Outputs:
  - `dist-release/anamnesis-firefox-extension-v{version}.zip`  (AMO-ready; excludes `service-worker.js`)
  - `dist-release/anamnesis-chromium-extension-v{version}.zip` (Chrome, Edge, Brave, Opera; transforms manifest)

Verifies:
  - `extension/manifest.json` has `browser_specific_settings.gecko.id`
  - `data_collection_permissions` is explicitly declared
  - Excludes `.DS_Store`, `__MACOSX`, `*.bak`, and hidden dotfiles
"""

import copy
import json
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXT_DIR = ROOT / "extension"
MANIFEST_PATH = EXT_DIR / "manifest.json"
OUT_DIR = ROOT / "dist-release"

SKIP_NAMES = {".DS_Store", "Thumbs.db", "__MACOSX"}
SKIP_SUFFIXES = {".bak", ".tmp", ".swp", ".swo", ".xpi", ".zip"}


def iter_extension_files(exclude_rel=None):
    exclude = set(exclude_rel or ())
    for path in sorted(EXT_DIR.rglob("*")):
        if not path.is_file():
            continue
        rel = path.relative_to(EXT_DIR)
        rel_posix = rel.as_posix()
        if any(part in SKIP_NAMES or part.startswith(".") for part in rel.parts):
            continue
        if path.suffix.lower() in SKIP_SUFFIXES:
            continue
        if rel_posix in exclude:
            continue
        yield path, rel_posix


def build_chromium_manifest(base_manifest: dict) -> dict:
    cm = copy.deepcopy(base_manifest)
    cm["background"] = {"service_worker": "service-worker.js"}
    if "sidebar_action" in cm:
        sidebar = cm.pop("sidebar_action")
        panel_path = (sidebar or {}).get("default_panel", "sidebar/sidebar.html")
        cm["side_panel"] = {"default_path": panel_path}
        perms = list(cm.get("permissions", []))
        if "sidePanel" not in perms:
            perms.append("sidePanel")
        cm["permissions"] = perms
    cm.pop("browser_specific_settings", None)
    return cm


def main() -> int:
    if not MANIFEST_PATH.is_file():
        print(f"ERROR: Missing {MANIFEST_PATH}", file=sys.stderr)
        return 1

    manifest = json.loads(MANIFEST_PATH.read_text(encoding="utf-8"))
    version = manifest.get("version", "0.0.0")
    gecko = manifest.get("browser_specific_settings", {}).get("gecko", {})
    gecko_id = gecko.get("id", "")
    data_perms = gecko.get("data_collection_permissions", {})

    if not gecko_id:
        print("ERROR: manifest.json missing browser_specific_settings.gecko.id", file=sys.stderr)
        return 1
    if "required" not in data_perms:
        print(
            "ERROR: manifest.json missing browser_specific_settings.gecko.data_collection_permissions",
            file=sys.stderr,
        )
        return 1

    OUT_DIR.mkdir(parents=True, exist_ok=True)

    # 1. Firefox AMO bundle (excludes Chromium-only service-worker.js)
    fx_zip_path = OUT_DIR / f"anamnesis-firefox-extension-v{version}.zip"
    fx_count = 0
    with zipfile.ZipFile(fx_zip_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        for path, rel_posix in iter_extension_files(exclude_rel={"service-worker.js"}):
            zf.write(path, rel_posix)
            fx_count += 1
    fx_size_kb = fx_zip_path.stat().st_size / 1024.0
    print(f"Packaged {fx_count} Firefox files -> {fx_zip_path} ({fx_size_kb:.1f} KB)")
    print(f"  Gecko ID: {gecko_id} · Version: {version}")

    # 2. Chromium MV3 bundle (Chrome, Edge, Brave, Opera)
    cr_zip_path = OUT_DIR / f"anamnesis-chromium-extension-v{version}.zip"
    cr_manifest = build_chromium_manifest(manifest)
    cr_count = 0
    with zipfile.ZipFile(cr_zip_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        for path, rel_posix in iter_extension_files(exclude_rel={"manifest.json"}):
            zf.write(path, rel_posix)
            cr_count += 1
        zf.writestr("manifest.json", json.dumps(cr_manifest, indent=2) + "\n")
        cr_count += 1
    cr_size_kb = cr_zip_path.stat().st_size / 1024.0
    print(f"Packaged {cr_count} Chromium files -> {cr_zip_path} ({cr_size_kb:.1f} KB)")
    print(f"  Targets: Chrome, Edge, Brave, Opera · Version: {version}")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
