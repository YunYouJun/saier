"""Unit tests for scripts/ci-detect-changes.py module-level CI routing."""

from __future__ import annotations

import importlib.util
from pathlib import Path
import sys
import unittest


def _load_module():
    path = Path(__file__).resolve().parent.parent / "scripts" / "ci-detect-changes.py"
    spec = importlib.util.spec_from_file_location("ci_detect_changes", path)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    sys.modules["ci_detect_changes"] = mod
    spec.loader.exec_module(mod)
    return mod


detector = _load_module()


class TestCiDetectChanges(unittest.TestCase):
    def test_docs_only_runs_only_web_lint(self):
        self.assertEqual(
            detector.classify_changed_paths(["docs/design/3d-reference-and-blender.md", "README.md"]),
            {
                "web_lint": True,
                "web_quality": False,
                "web_test": False,
                "rust_core": False,
                "macos_native": False,
                "windows_native": False,
            },
        )

    def test_saier_wasm_skips_macos_and_windows_desktop_runners(self):
        self.assertEqual(
            detector.classify_changed_paths(["crates/saier-wasm/src/lib.rs"]),
            {
                "web_lint": False,
                "web_quality": True,
                "web_test": True,
                "rust_core": True,
                "macos_native": False,
                "windows_native": False,
            },
        )

    def test_web_package_runs_quality_and_test_only(self):
        self.assertEqual(
            detector.classify_changed_paths(["packages/core/src/surface/sampler.ts"]),
            {
                "web_lint": False,
                "web_quality": True,
                "web_test": True,
                "rust_core": False,
                "macos_native": False,
                "windows_native": False,
            },
        )

    def test_standalone_merch_runs_the_web_package_checks(self):
        self.assertEqual(
            detector.classify_changed_paths(["apps/merch/src/workshop.ts"]),
            detector.classify_changed_paths(["packages/print/src/artwork.ts"]),
        )

    def test_macos_only_runs_macos_native(self):
        self.assertEqual(
            detector.classify_changed_paths(["apps/macos/Sources/SaierMac/StudioModel.swift"]),
            {
                "web_lint": False,
                "web_quality": False,
                "web_test": False,
                "rust_core": False,
                "macos_native": True,
                "windows_native": False,
            },
        )

    def test_apple_core_runs_macos_native_without_web_tests(self):
        self.assertEqual(
            detector.classify_changed_paths(["apps/apple-core/Sources/SaierAppleCore/Studio.swift"]),
            {
                "web_lint": False,
                "web_quality": False,
                "web_test": False,
                "rust_core": False,
                "macos_native": True,
                "windows_native": False,
            },
        )

    def test_ipad_only_runs_web_lint_until_ipad_job_exists(self):
        self.assertEqual(
            detector.classify_changed_paths(["apps/ipad/project.yml"]),
            {
                "web_lint": True,
                "web_quality": False,
                "web_test": False,
                "rust_core": False,
                "macos_native": False,
                "windows_native": False,
            },
        )

    def test_windows_only_runs_windows_native(self):
        self.assertEqual(
            detector.classify_changed_paths(["apps/windows/Dialogs/StudioSettingsDialog.cs"]),
            {
                "web_lint": False,
                "web_quality": False,
                "web_test": False,
                "rust_core": False,
                "macos_native": False,
                "windows_native": True,
            },
        )

    def test_merch_windows_and_dxc_scripts_run_windows_native(self):
        expected = {
            "web_lint": False,
            "web_quality": False,
            "web_test": False,
            "rust_core": False,
            "macos_native": False,
            "windows_native": True,
        }
        for path in [
            "apps/merch-windows/App.xaml.cs",
            "scripts/bundle-merch-windows.ps1",
            "scripts/run-merch-windows.ps1",
            "scripts/ensure-merch-dxc.ps1",
            "scripts/windows-merch-installer.nsi",
        ]:
            self.assertEqual(detector.classify_changed_paths([path]), expected, path)

    def test_blender_addon_runs_rust_core_only(self):
        self.assertEqual(
            detector.classify_changed_paths(["addons/blender-saier-bridge/mockup_render.py"]),
            {
                "web_lint": False,
                "web_quality": False,
                "web_test": False,
                "rust_core": True,
                "macos_native": False,
                "windows_native": False,
            },
        )

    def test_studio_crate_runs_all_native_without_web_test(self):
        self.assertEqual(
            detector.classify_changed_paths(["crates/saier-studio/src/controller.rs"]),
            {
                "web_lint": False,
                "web_quality": False,
                "web_test": False,
                "rust_core": True,
                "macos_native": True,
                "windows_native": True,
            },
        )

    def test_workflow_routing_edit_skips_scarce_macos_and_windows(self):
        res = detector.classify_changed_paths([
            ".github/workflows/ci.yml",
            ".github/workflows/rust.yml",
            "scripts/ci-detect-changes.py",
        ])
        self.assertFalse(res["web_lint"])  # deduplicated by web_quality
        self.assertTrue(res["web_quality"])
        self.assertFalse(res["web_test"])
        self.assertTrue(res["rust_core"])
        self.assertFalse(res["macos_native"])
        self.assertFalse(res["windows_native"])

    def test_empty_list_fails_open(self):
        self.assertEqual(
            detector.classify_changed_paths([]),
            {
                "web_lint": False,
                "web_quality": True,
                "web_test": True,
                "rust_core": True,
                "macos_native": True,
                "windows_native": True,
            },
        )


if __name__ == "__main__":
    unittest.main()
