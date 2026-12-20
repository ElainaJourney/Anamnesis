#!/usr/bin/env python3
"""
generate_update_manifest.py — Build a Tauri v2 + Freenet-compatible `latest.json`
update manifest with SHA-256 checksums for Anamnesis release installers.

Usage:
  python3 packaging/generate_update_manifest.py <version> <artifacts_dir> <base_url> [out_json]
"""

import datetime
import hashlib
import json
import sys
from pathlib import Path


def detect_target(filename: str) -> str:
    low = filename.lower()
    if low.endswith(".dmg") or low.endswith(".app.tar.gz"):
        return "darwin-aarch64" if ("aarch64" in low or "arm64" in low) else "darwin-x86_64"
    if low.endswith(".appimage") or low.endswith(".deb") or low.endswith(".rpm"):
        return "linux-aarch64" if ("aarch64" in low or "arm64" in low) else "linux-x86_64"
    if low.endswith(".msi") or low.endswith(".exe"):
        return "windows-aarch64" if ("aarch64" in low or "arm64" in low) else "windows-x86_64"
    return ""


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    if len(sys.argv) < 4:
        print(
            "Usage: generate_update_manifest.py <version> <artifacts_dir> <base_url> [out_json]",
            file=sys.stderr,
        )
        return 2

    version = sys.argv[1].lstrip("vV")
    artifacts_dir = Path(sys.argv[2])
    base_url = sys.argv[3].rstrip("/")
    out_path = Path(sys.argv[4]) if len(sys.argv) >= 5 else artifacts_dir / "latest.json"

    if not artifacts_dir.is_dir():
        print(f"ERROR: Not a directory: {artifacts_dir}", file=sys.stderr)
        return 1

    platforms = {}
    for entry in sorted(artifacts_dir.iterdir()):
        if not entry.is_file():
            continue
        target = detect_target(entry.name)
        if not target:
            continue
        sig_path = entry.with_suffix(entry.suffix + ".sig")
        sig = sig_path.read_text(encoding="utf-8").strip() if sig_path.is_file() else ""
        platforms[target] = {
            "url": f"{base_url}/{entry.name}",
            "signature": sig,
            "sha256": sha256_file(entry),
        }

    manifest = {
        "version": version,
        "notes": f"Anamnesis v{version} release",
        "pub_date": datetime.datetime.now(datetime.timezone.utc).isoformat().replace("+00:00", "Z"),
        "platforms": platforms,
    }
    out_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {out_path} with {len(platforms)} platform asset(s)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
