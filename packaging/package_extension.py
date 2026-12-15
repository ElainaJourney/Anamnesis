#!/usr/bin/env python3
"""
package_extension.py — Build an AMO-ready Firefox MV3 ZIP bundle from `extension/`.

Verifies:
  - `extension/manifest.json` has `browser_specific_settings.gecko.id`
  - `data_collection_permissions` is explicitly declared
  - Excludes `.DS_Store`, `__MACOSX`, `*.bak`, and hidden dotfiles
"""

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
    zip_path = OUT_DIR / f"anamnesis-firefox-extension-v{version}.zip"

    count = 0
    with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        for path in sorted(EXT_DIR.rglob("*")):
            if not path.is_file():
                continue
            rel = path.relative_to(EXT_DIR)
            if any(part in SKIP_NAMES or part.startswith(".") for part in rel.parts):
                continue
            if path.suffix.lower() in SKIP_SUFFIXES:
                continue
            zf.write(path, rel.as_posix())
            count += 1

    size_kb = zip_path.stat().st_size / 1024.0
    print(f"Packaged {count} extension files -> {zip_path} ({size_kb:.1f} KB)")
    print(f"  Gecko ID: {gecko_id} · Version: {version}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
