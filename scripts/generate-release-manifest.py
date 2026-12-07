#!/usr/bin/env python3
"""Generate deterministic SHA256SUMS.txt and app-release-manifest.v1 JSON."""

from __future__ import annotations

import argparse
import datetime
import fnmatch
import hashlib
import json
from pathlib import Path

DEFAULT_ASSET_RULES: list[tuple[str, str]] = [
    ("macosArm64Dmg", "Saier-Studio-macos-*.dmg"),
    ("macosArm64Zip", "Saier-Studio-macos-*.zip"),
    ("windowsX64Zip", "Saier-Studio-windows-x86_64.zip"),
    ("linuxX64Cli", "saier-studio-cli-linux-x86_64.tar.gz"),
    ("windowsX64Cli", "saier-studio-cli-windows-x86_64.zip"),
    ("blenderExtension", "saier-studio-blender-bridge.zip"),
]


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Compute sorted SHA256 checksums and emit an app-release-manifest.v1 JSON file."
    )
    parser.add_argument("--assets-dir", required=True, type=Path, help="Directory containing release artifacts.")
    parser.add_argument("--tag", required=True, help="Git release tag (e.g. studio-v0.1.0).")
    parser.add_argument("--repo", required=True, help="GitHub owner/repo slug (e.g. YunYouJun/saier).")
    parser.add_argument("--product", default="Saier Studio", help="Human-readable product name.")
    parser.add_argument("--homepage", default="https://www.yunle.fun/apps/saier", help="Landing page URL.")
    parser.add_argument("--tag-prefix", default="studio-v", help="Prefix stripped before SemVer version.")
    parser.add_argument("--manifest-name", default="studio-latest.json", help="Output manifest filename.")
    parser.add_argument("--checksums-name", default="SHA256SUMS.txt", help="Output checksums filename.")
    parser.add_argument(
        "--asset-rule",
        action="append",
        default=[],
        help="Repeatable KEY=GLOB rule (e.g. macosArm64Dmg=MyApp-macos-*.dmg).",
    )
    return parser.parse_args()


def parse_asset_rules(raw_rules: list[str]) -> list[tuple[str, str]]:
    if not raw_rules:
        return DEFAULT_ASSET_RULES
    parsed: list[tuple[str, str]] = []
    for item in raw_rules:
        if "=" not in item:
            raise ValueError(f"invalid --asset-rule '{item}': expected KEY=PATTERN")
        key, pattern = item.split("=", 1)
        key = key.strip()
        pattern = pattern.strip()
        if not key or not pattern:
            raise ValueError(f"invalid --asset-rule '{item}': empty key or pattern")
        parsed.append((key, pattern))
    return parsed


def normalize_version(tag: str, tag_prefix: str) -> str:
    if tag_prefix and tag.startswith(tag_prefix):
        return tag[len(tag_prefix) :]
    if tag.startswith("v"):
        return tag[1:]
    return tag


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def build_manifest(
    *,
    assets_dir: Path,
    tag: str,
    repo: str,
    product: str,
    homepage: str,
    tag_prefix: str,
    manifest_name: str,
    checksums_name: str,
    rules: list[tuple[str, str]],
) -> tuple[dict[str, object], str]:
    excluded = {manifest_name, checksums_name}
    files = sorted(
        (p for p in assets_dir.iterdir() if p.is_file() and p.name not in excluded),
        key=lambda p: p.name,
    )
    base_url = f"https://github.com/{repo}/releases/download/{tag}"

    digests: dict[str, str] = {}
    sizes: dict[str, int] = {}
    checksum_lines: list[str] = []
    for file_path in files:
        digest = sha256_file(file_path)
        digests[file_path.name] = digest
        sizes[file_path.name] = file_path.stat().st_size
        checksum_lines.append(f"{digest}  {file_path.name}")

    assets: dict[str, dict[str, object]] = {}
    for key, pattern in rules:
        matched = next((p for p in files if fnmatch.fnmatch(p.name, pattern)), None)
        if matched is None:
            continue
        assets[key] = {
            "name": matched.name,
            "url": f"{base_url}/{matched.name}",
            "size": sizes[matched.name],
            "sha256": digests[matched.name],
        }

    version = normalize_version(tag, tag_prefix)
    manifest: dict[str, object] = {
        "schemaVersion": 1,
        "product": product,
        "tag": tag,
        "version": version,
        "prerelease": "-" in version,
        "publishedAt": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "homepage": homepage,
        "releaseUrl": f"https://github.com/{repo}/releases/tag/{tag}",
        "checksumsUrl": f"{base_url}/{checksums_name}",
        "assets": assets,
    }
    checksums_text = "\n".join(checksum_lines) + ("\n" if checksum_lines else "")
    return manifest, checksums_text


def main() -> int:
    args = parse_args()
    rules = parse_asset_rules(args.asset_rule)
    manifest, checksums_text = build_manifest(
        assets_dir=args.assets_dir,
        tag=args.tag,
        repo=args.repo,
        product=args.product,
        homepage=args.homepage,
        tag_prefix=args.tag_prefix,
        manifest_name=args.manifest_name,
        checksums_name=args.checksums_name,
        rules=rules,
    )
    (args.assets_dir / args.checksums_name).write_text(checksums_text, encoding="utf-8")
    (args.assets_dir / args.manifest_name).write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
