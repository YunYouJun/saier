#!/usr/bin/env python3
"""Module-level CI change classifier for the unified Saier monorepo workflow.

Uses native ``git diff`` (zero third-party actions) and routes changes so docs-only
or Web/WASM commits never queue scarce macOS or Windows desktop runners.
"""

from __future__ import annotations

import argparse
import os
import subprocess
import sys
from typing import Iterable

OUTPUT_KEYS = (
    "web_lint",
    "web_quality",
    "web_test",
    "rust_core",
    "macos_native",
    "windows_native",
)

ZERO_SHA = "0" * 40


def _fail_open() -> dict[str, bool]:
    return {
        "web_lint": False,
        "web_quality": True,
        "web_test": True,
        "rust_core": True,
        "macos_native": True,
        "windows_native": True,
    }


def _normalize(path: str) -> str:
    norm = path.strip().replace("\\", "/")
    while norm.startswith("./"):
        norm = norm[2:]
    return norm.lstrip("/")


def _is_web_path(p: str) -> bool:
    if p.startswith((
        "apps/merch/",
        "packages/",
        "site/",
        "examples/",
        "e2e/",
        "public/",
        "schemas/",
        "crates/saier-wasm/",
    )):
        return True
    if p.startswith("test/") and p.endswith(".test.ts"):
        return True
    if p in {
        "package.json",
        "pnpm-lock.yaml",
        "pnpm-workspace.yaml",
        "tsconfig.json",
        "vitest.config.ts",
    }:
        return True
    if p.startswith(("eslint.config.", "playwright")):
        return True
    return False


def _is_macos_script(p: str) -> bool:
    return p in {
        "scripts/bundle-macos-native.sh",
        "scripts/build-apple-ffi.sh",
    } or p.startswith("scripts/macos-")


def _is_windows_script(p: str) -> bool:
    return p in {
        "scripts/bundle-windows-native.ps1",
        "scripts/bundle-merch-windows.ps1",
        "scripts/run-merch-windows.ps1",
        "scripts/ensure-merch-dxc.ps1",
        "scripts/test-windows-studio.ps1",
        "scripts/verify-windows-bundle.py",
        "scripts/windows-winui-installer.nsi",
        "scripts/windows-merch-installer.nsi",
    }


def _is_release_or_mobile_only(p: str) -> bool:
    if p.startswith(("apps/mobile/", "apps/ipad/")) or p == "scripts/build-ipad.sh":
        return True
    if p in {
        "scripts/ci-macos-keychain.sh",
        "scripts/lib-macos-codesign.sh",
        "scripts/benchmark-studio.ps1",
        "scripts/run-windows-native.ps1",
        "scripts/verify-windows-release.py",
    }:
        return True
    if p in {
        ".github/workflows/release.yml",
        ".github/workflows/studio-release.yml",
        ".github/workflows/studio-verify.yml",
        ".github/workflows/compatibility.yml",
    }:
        return True
    return False


def classify_changed_paths(paths: Iterable[str]) -> dict[str, bool]:
    """Classifies changed repository-relative paths into CI workflow switches."""
    normalized = [_normalize(p) for p in paths if _normalize(p)]
    if not normalized:
        return _fail_open()

    out = {k: False for k in OUTPUT_KEYS}

    for p in normalized:
        if p.startswith("docs/") or (p.endswith(".md") and "/" not in p):
            out["web_lint"] = True
            continue

        if p == "crates/saier-wasm" or p.startswith("crates/saier-wasm/"):
            out["web_quality"] = True
            out["web_test"] = True
            out["rust_core"] = True
            continue

        if p.startswith("crates/"):
            out["rust_core"] = True
            out["macos_native"] = True
            out["windows_native"] = True
            continue

        if p in {"Cargo.toml", "Cargo.lock", "rust-toolchain.toml"}:
            out["rust_core"] = True
            out["macos_native"] = True
            out["windows_native"] = True
            continue

        if p.startswith(("apps/macos/", "apps/apple-core/")) or _is_macos_script(p):
            out["macos_native"] = True
            continue

        if p.startswith(("apps/windows/", "apps/merch-windows/")) or _is_windows_script(p):
            out["windows_native"] = True
            continue

        if p == "test/verify_windows_bundle.py":
            out["rust_core"] = True
            out["windows_native"] = True
            continue

        if p.startswith("addons/") or p == "scripts/package-blender-addon.sh":
            out["rust_core"] = True
            continue

        if p == ".github/workflows/ci.yml":
            out["web_lint"] = True
            out["web_quality"] = True
            out["rust_core"] = True
            continue

        if p in {
            ".github/workflows/rust.yml",
            "scripts/ci-detect-changes.py",
            "test/ci_detect_changes.py",
        }:
            out["web_lint"] = True
            out["rust_core"] = True
            continue

        if _is_web_path(p):
            out["web_quality"] = True
            out["web_test"] = True
            continue

        if _is_release_or_mobile_only(p):
            out["web_lint"] = True
            continue

        # Safe default for any other unclassified source/config change.
        out["web_quality"] = True
        out["web_test"] = True

    # `quality` already executes `pnpm lint`, so avoid running duplicate lint job.
    if out["web_quality"]:
        out["web_lint"] = False

    return out


def _git_output(args: list[str]) -> list[str] | None:
    try:
        res = subprocess.run(
            ["git", *args],
            check=True,
            capture_output=True,
            text=True,
        )
    except (OSError, subprocess.CalledProcessError):
        return None
    return [line.strip() for line in res.stdout.splitlines() if line.strip()]


def _ensure_commit_present(sha: str) -> bool:
    if not sha or sha == ZERO_SHA:
        return False
    if _git_output(["cat-file", "-t", sha]) == ["commit"]:
        return True
    try:
        subprocess.run(
            ["git", "fetch", "--no-tags", "--depth=50", "origin", sha],
            check=True,
            capture_output=True,
            text=True,
        )
    except (OSError, subprocess.CalledProcessError):
        return False
    return _git_output(["cat-file", "-t", sha]) == ["commit"]


def detect_changed_paths_from_git(
    event: str,
    before: str,
    base: str,
    head: str,
) -> list[str] | None:
    if event == "workflow_dispatch":
        return None
    if event == "pull_request":
        if not base or not head:
            return None
        _ensure_commit_present(base)
        return _git_output(["diff", "--name-only", f"{base}...{head}"])
    if event == "push":
        if not before or before == ZERO_SHA or not head:
            return None
        if not _ensure_commit_present(before):
            return None
        return _git_output(["diff", "--name-only", f"{before}..{head}"])
    return None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Classify changed files for Saier CI.")
    parser.add_argument("--event", default=os.environ.get("GITHUB_EVENT_NAME", ""))
    parser.add_argument("--before", default="")
    parser.add_argument("--base", default="")
    parser.add_argument("--head", default="HEAD")
    parser.add_argument("--github-output", default="")
    args = parser.parse_args(argv)

    changed = detect_changed_paths_from_git(
        event=args.event,
        before=args.before,
        base=args.base,
        head=args.head,
    )
    flags = _fail_open() if changed is None else classify_changed_paths(changed)

    print(
        f"CI route ({args.event or 'local'}, "
        f"{'fail-open' if changed is None else f'{len(changed)} files'}): {flags}"
    )
    if args.github_output:
        with open(args.github_output, "a", encoding="utf-8") as fh:
            for key in OUTPUT_KEYS:
                fh.write(f"{key}={'true' if flags[key] else 'false'}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
