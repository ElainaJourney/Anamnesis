#!/usr/bin/env python3
"""
generate_update_manifest.py — Build a Tauri v2 + Freenet-compatible `latest.json`
update manifest with SHA-256 checksums and optional Ed25519 signatures for Anamnesis
release installers.

When `ANAMNESIS_RELEASE_SIGNING_KEY_HEX` (64 hex chars = 32-byte Ed25519 private seed)
is set in the environment and no `.sig` sidecar exists, signs the lowercase SHA-256
digest hex string (matching `updater_service.rs::verify_ed25519_signature`).

Usage:
  python3 packaging/generate_update_manifest.py <version> <artifacts_dir> <base_url> [out_json]
"""

import datetime
import hashlib
import json
import os
import sys
from pathlib import Path


def detect_target_and_priority(filename: str) -> tuple[str, int]:
    low = filename.lower()
    if low.endswith(".dmg"):
        return ("darwin-aarch64" if ("aarch64" in low or "arm64" in low) else "darwin-x86_64", 2)
    if low.endswith(".app.tar.gz"):
        return ("darwin-aarch64" if ("aarch64" in low or "arm64" in low) else "darwin-x86_64", 1)
    if low.endswith(".appimage"):
        return ("linux-aarch64" if ("aarch64" in low or "arm64" in low) else "linux-x86_64", 3)
    if low.endswith(".deb"):
        return ("linux-aarch64" if ("aarch64" in low or "arm64" in low) else "linux-x86_64", 2)
    if low.endswith(".rpm"):
        return ("linux-aarch64" if ("aarch64" in low or "arm64" in low) else "linux-x86_64", 1)
    if low.endswith(".exe"):
        return ("windows-aarch64" if ("aarch64" in low or "arm64" in low) else "windows-x86_64", 2)
    if low.endswith(".msi"):
        return ("windows-aarch64" if ("aarch64" in low or "arm64" in low) else "windows-x86_64", 1)
    return ("", 0)


def detect_target(filename: str) -> str:
    return detect_target_and_priority(filename)[0]


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def sign_sha256_hex_ed25519(digest_hex: str, seed_hex: str) -> str:
    clean = seed_hex.strip()
    if not clean:
        return ""
    seed = bytes.fromhex(clean)
    if len(seed) != 32:
        raise ValueError("ANAMNESIS_RELEASE_SIGNING_KEY_HEX must be 32 bytes (64 hex chars)")
    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    except ImportError as exc:
        raise RuntimeError(
            "Install `cryptography` (pip install cryptography) to sign update manifests with Ed25519"
        ) from exc
    key = Ed25519PrivateKey.from_private_bytes(seed)
    return key.sign(digest_hex.encode("ascii")).hex()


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
    signing_key_hex = os.environ.get("ANAMNESIS_RELEASE_SIGNING_KEY_HEX", "").strip()

    if not artifacts_dir.is_dir():
        print(f"ERROR: Not a directory: {artifacts_dir}", file=sys.stderr)
        return 1

    best_by_target: dict[str, tuple[int, Path]] = {}
    for entry in sorted(artifacts_dir.iterdir()):
        if not entry.is_file():
            continue
        target, prio = detect_target_and_priority(entry.name)
        if not target:
            continue
        prev = best_by_target.get(target)
        if prev is None or prio > prev[0]:
            best_by_target[target] = (prio, entry)

    platforms = {}
    for target in sorted(best_by_target):
        entry = best_by_target[target][1]
        digest = sha256_file(entry)
        sig_path = entry.with_suffix(entry.suffix + ".sig")
        if sig_path.is_file():
            sig = sig_path.read_text(encoding="utf-8").strip()
        elif signing_key_hex:
            sig = sign_sha256_hex_ed25519(digest, signing_key_hex)
        else:
            sig = ""
        platforms[target] = {
            "url": f"{base_url}/{entry.name}",
            "signature": sig,
            "sha256": digest,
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
