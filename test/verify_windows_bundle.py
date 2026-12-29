"""Unit tests for scripts/verify-windows-bundle.py."""

import importlib.util
from pathlib import Path
import struct
import sys
import tempfile
import unittest
import zipfile

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location(
    "verify_windows_bundle", ROOT / "scripts" / "verify-windows-bundle.py"
)
assert SPEC is not None and SPEC.loader is not None
MOD = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = MOD
SPEC.loader.exec_module(MOD)


def build_synthetic_pe64(
    *,
    machine: int = 0x8664,
    subsystem: int = 2,
    imports: tuple[str, ...] = (),
    delay_imports: tuple[str, ...] = (),
    manifest: str = "",
) -> bytes:
    """Build a minimal valid PE32+ image with configurable imports and manifest."""
    pe_off = 0x80
    opt_size = 0xF0  # standard PE32+ optional header with 16 data directories
    sec_off = pe_off + 24 + opt_size
    sec_rva = 0x1000
    sec_raw = 0x200

    # Assemble .rdata payload: import table, delay-import table, strings, manifest
    payload = bytearray()

    def alloc_cstr(text: str) -> int:
        rva = sec_rva + len(payload)
        payload.extend(text.encode("ascii") + b"\0")
        return rva

    imp_rva = imp_size = 0
    if imports:
        imp_rva = sec_rva + len(payload)
        imp_start = len(payload)
        payload.extend(b"\0" * (20 * (len(imports) + 1)))
        for idx, dll in enumerate(imports):
            name_rva = alloc_cstr(dll)
            struct.pack_into("<I", payload, imp_start + idx * 20 + 12, name_rva)
        imp_size = len(payload) - imp_start

    delay_rva = delay_size = 0
    if delay_imports:
        delay_rva = sec_rva + len(payload)
        delay_start = len(payload)
        payload.extend(b"\0" * (32 * (len(delay_imports) + 1)))
        for idx, dll in enumerate(delay_imports):
            name_rva = alloc_cstr(dll)
            struct.pack_into("<I", payload, delay_start + idx * 32 + 4, name_rva)
        delay_size = len(payload) - delay_start

    if manifest:
        payload.extend(manifest.encode("utf-8"))

    raw_size = max(0x200, ((len(payload) + 0x1FF) // 0x200) * 0x200)
    buf = bytearray(sec_raw + raw_size)
    buf[0:2] = b"MZ"
    struct.pack_into("<I", buf, 0x3C, pe_off)
    buf[pe_off : pe_off + 4] = b"PE\0\0"
    struct.pack_into("<H", buf, pe_off + 4, machine)
    struct.pack_into("<H", buf, pe_off + 6, 1)  # 1 section
    struct.pack_into("<H", buf, pe_off + 20, opt_size)

    opt_off = pe_off + 24
    struct.pack_into("<H", buf, opt_off, 0x20B)  # PE32+
    struct.pack_into("<H", buf, opt_off + 68, subsystem)
    struct.pack_into("<I", buf, opt_off + 108, 16)  # NumberOfRvaAndSizes
    dd_off = opt_off + 112
    if imp_rva:
        struct.pack_into("<II", buf, dd_off + 1 * 8, imp_rva, imp_size)
    if delay_rva:
        struct.pack_into("<II", buf, dd_off + 13 * 8, delay_rva, delay_size)

    buf[sec_off : sec_off + 8] = b".rdata\0\0"
    struct.pack_into("<IIII", buf, sec_off + 8, len(payload), sec_rva, raw_size, sec_raw)
    buf[sec_raw : sec_raw + len(payload)] = payload
    return bytes(buf)


def build_valid_manifest(*files: str) -> str:
    file_entries = "".join(f'<asmv3:file name="{name}"></asmv3:file>' for name in files)
    return (
        '<assembly manifestVersion="1.0" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">'
        f"{file_entries}"
        "<application><windowsSettings>"
        "<dpiAwareness>PerMonitorV2</dpiAwareness>"
        "</windowsSettings></application></assembly>"
    )


def build_valid_saierwin_dll(missing_types: tuple[str, ...] = ()) -> bytes:
    parts = [b"WinRT.SaierWinVtableClasses\0"]
    for t in MOD.REQUIRED_CSWINRT_TYPES:
        if t not in missing_types:
            parts.append(f"SaierWin_{t}WinRTTypeDetails\0".encode("ascii"))
    return build_synthetic_pe64(imports=("mscoree.dll",)) + b"".join(parts)


def make_bundle_dir(
    root: Path,
    *,
    aot: bool = False,
    ffi_imports: tuple[str, ...] = ("kernel32.dll", "dxgi.dll"),
    ffi_delay_imports: tuple[str, ...] = (),
    manifest_files: tuple[str, ...] = ("Microsoft.WindowsAppRuntime.dll", "Microsoft.ui.xaml.dll"),
    omit_files: tuple[str, ...] = (),
    extra_files: dict[str, bytes] | None = None,
    missing_cswinrt_types: tuple[str, ...] = (),
) -> Path:
    files: dict[str, bytes] = {
        "SaierWin.exe": build_synthetic_pe64(
            subsystem=2,
            imports=("KERNEL32.dll", "SHELL32.dll"),
            manifest=build_valid_manifest(*manifest_files),
        ),
        "SaierWin.pri": b"pri-data",
        "App.xbf": b"XBF\0app",
        "MainWindow.xbf": b"XBF\0main",
        "saier_studio_ffi.dll": build_synthetic_pe64(
            imports=ffi_imports, delay_imports=ffi_delay_imports
        ),
        "AppIcon.ico": b"ico",
        "AppLogo.png": b"png",
        "README.txt": b"readme",
        "Microsoft.WindowsAppRuntime.dll": build_synthetic_pe64(imports=("KERNEL32.dll",)),
        "Microsoft.ui.xaml.dll": build_synthetic_pe64(imports=("DWrite.dll", "d2d1.dll")),
    }
    if not aot:
        files["SaierWin.dll"] = build_valid_saierwin_dll(missing_cswinrt_types)
        files["coreclr.dll"] = build_synthetic_pe64(imports=("KERNEL32.dll",))
        files["SaierWin.deps.json"] = b'{"targets":{}}'
    if extra_files:
        files.update(extra_files)
    for name in omit_files:
        files.pop(name, None)

    for rel, content in files.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
    return root


class VerifyWindowsBundleTests(unittest.TestCase):
    def test_valid_trimmed_bundle_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = make_bundle_dir(Path(tmp))
            self.assertEqual(MOD.verify_bundle_dir(bundle), [])

    def test_valid_aot_bundle_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = make_bundle_dir(Path(tmp), aot=True)
            self.assertEqual(MOD.verify_bundle_dir(bundle, aot=True), [])

    def test_rejects_vcruntime140_import(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = make_bundle_dir(
                Path(tmp), ffi_imports=("kernel32.dll", "VCRUNTIME140.dll")
            )
            errors = MOD.verify_bundle_dir(bundle)
            self.assertTrue(
                any("VCRUNTIME140.dll" in e and "saier_studio_ffi.dll" in e for e in errors),
                errors,
            )

    def test_rejects_vcruntime_delay_import(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = make_bundle_dir(
                Path(tmp), ffi_delay_imports=("MSVCP140.dll",)
            )
            errors = MOD.verify_bundle_dir(bundle)
            self.assertTrue(any("MSVCP140.dll" in e for e in errors), errors)

    def test_rejects_missing_app_xbf(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = make_bundle_dir(Path(tmp), omit_files=("App.xbf",))
            errors = MOD.verify_bundle_dir(bundle)
            self.assertTrue(any("App.xbf" in e for e in errors), errors)

    def test_rejects_missing_sxs_manifest_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = make_bundle_dir(
                Path(tmp),
                manifest_files=("Microsoft.WindowsAppRuntime.dll", "MissingGhost.dll"),
            )
            errors = MOD.verify_bundle_dir(bundle)
            self.assertTrue(any("MissingGhost.dll" in e for e in errors), errors)

    def test_rejects_missing_cswinrt_type_details(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = make_bundle_dir(
                Path(tmp), missing_cswinrt_types=("LayerRowViewModel",)
            )
            errors = MOD.verify_bundle_dir(bundle)
            self.assertTrue(any("LayerRowViewModel" in e for e in errors), errors)

    def test_rejects_leaked_pdb_and_msquic(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = make_bundle_dir(
                Path(tmp),
                extra_files={
                    "sub/leaked.pdb": b"pdb",
                    "msquic.dll": build_synthetic_pe64(imports=("KERNEL32.dll",)),
                },
            )
            errors = MOD.verify_bundle_dir(bundle)
            self.assertTrue(any("leaked.pdb" in e for e in errors), errors)
            self.assertTrue(any("msquic.dll" in e for e in errors), errors)

    def test_rejects_msquic_in_deps_json(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = make_bundle_dir(
                Path(tmp),
                extra_files={"SaierWin.deps.json": b'{"native":{"msquic.dll":{}}}'},
            )
            errors = MOD.verify_bundle_dir(bundle)
            self.assertTrue(any("msquic.dll" in e and "deps.json" in e for e in errors), errors)

    def test_cli_binary_checks(self):
        clean_cli = build_synthetic_pe64(subsystem=3, imports=("kernel32.dll", "WS2_32.dll"))
        dirty_cli = build_synthetic_pe64(subsystem=3, imports=("kernel32.dll", "VCRUNTIME140.dll"))
        self.assertEqual(MOD.verify_cli_binary_bytes("saier-studio.exe", clean_cli), [])
        errors = MOD.verify_cli_binary_bytes("saier-studio.exe", dirty_cli)
        self.assertTrue(any("VCRUNTIME140.dll" in e for e in errors), errors)

    def test_cli_zip_checks(self):
        with tempfile.TemporaryDirectory() as tmp:
            zp = Path(tmp) / "cli.zip"
            with zipfile.ZipFile(zp, "w") as zf:
                zf.writestr(
                    "saier-studio.exe",
                    build_synthetic_pe64(subsystem=3, imports=("kernel32.dll",)),
                )
            self.assertEqual(MOD.verify_cli_zip(zp), [])

    def _make_merch_bundle(
        self,
        root: Path,
        *,
        ffi_imports: tuple[str, ...] = ("kernel32.dll", "dxgi.dll"),
        dxc_imports: tuple[str, ...] = ("KERNEL32.dll", "ole32.dll", "OLEAUT32.dll", "ADVAPI32.dll"),
        dxc_machine: int = 0x8664,
        dxil_delay_imports: tuple[str, ...] = (),
        omit_files: tuple[str, ...] = (),
        missing_cswinrt_types: tuple[str, ...] = (),
    ) -> Path:
        parts = [b"WinRT.SaierMerchWinVtableClasses\0"]
        for t in MOD.APP_PROFILES["merch"]["cswinrt_types"]:
            if t not in missing_cswinrt_types:
                parts.append(f"SaierMerchWin_{t}WinRTTypeDetails\0".encode("ascii"))
        files: dict[str, bytes] = {
            "SaierMerchWin.exe": build_synthetic_pe64(
                subsystem=2,
                imports=("KERNEL32.dll", "SHELL32.dll"),
                manifest=build_valid_manifest(
                    "Microsoft.WindowsAppRuntime.dll", "Microsoft.ui.xaml.dll"
                ),
            ),
            "SaierMerchWin.dll": build_synthetic_pe64(imports=("mscoree.dll",)) + b"".join(parts),
            "SaierMerchWin.pri": b"pri-data",
            "SaierMerchWin.deps.json": b'{"targets":{}}',
            "App.xbf": b"XBF\0app",
            "MainWindow.xbf": b"XBF\0main",
            "saier_merch_ffi.dll": build_synthetic_pe64(imports=ffi_imports),
            "dxcompiler.dll": build_synthetic_pe64(machine=dxc_machine, imports=dxc_imports),
            "dxil.dll": build_synthetic_pe64(
                imports=("KERNEL32.dll", "ADVAPI32.dll", "ole32.dll"),
                delay_imports=dxil_delay_imports,
            ),
            "LICENSE-DXC-MS.txt": b"Microsoft Software License Terms",
            "LICENSE-DXC-LLVM.txt": b"LLVM License",
            "AppIcon.ico": b"ico",
            "AppLogo.png": b"png",
            "README.txt": b"readme",
            "coreclr.dll": build_synthetic_pe64(imports=("KERNEL32.dll",)),
            "Microsoft.WindowsAppRuntime.dll": build_synthetic_pe64(imports=("KERNEL32.dll",)),
            "Microsoft.ui.xaml.dll": build_synthetic_pe64(imports=("DWrite.dll", "d2d1.dll")),
            "Assets/DemoArt/yun-alpha-compressed.webp": b"webp",
            "Assets/DemoArt/yun-good-alpha-compressed.png": b"png",
            "Assets/DemoArt/yun-good-with-bg.jpg": b"jpg",
        }
        for name in omit_files:
            files.pop(name, None)
        for rel, content in files.items():
            path = root / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(content)
        return root

    def test_merch_valid_bundle_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = self._make_merch_bundle(Path(tmp))
            self.assertEqual(MOD.verify_bundle_dir(bundle, app="merch"), [])

    def test_merch_rejects_missing_demo_art(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = self._make_merch_bundle(
                Path(tmp), omit_files=("Assets/DemoArt/yun-alpha-compressed.webp",)
            )
            errors = MOD.verify_bundle_dir(bundle, app="merch")
            self.assertTrue(any("yun-alpha-compressed.webp" in e for e in errors), errors)

    def test_merch_rejects_missing_cswinrt_type_and_crt_import(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = self._make_merch_bundle(
                Path(tmp),
                ffi_imports=("kernel32.dll", "VCRUNTIME140.dll"),
                missing_cswinrt_types=("TemplateSilhouetteBadge",),
            )
            errors = MOD.verify_bundle_dir(bundle, app="merch")
            self.assertTrue(any("TemplateSilhouetteBadge" in e for e in errors), errors)
            self.assertTrue(any("VCRUNTIME140.dll" in e for e in errors), errors)

    def test_merch_rejects_missing_dxcompiler_and_dxil(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = self._make_merch_bundle(
                Path(tmp), omit_files=("dxcompiler.dll", "dxil.dll")
            )
            errors = MOD.verify_bundle_dir(bundle, app="merch")
            self.assertTrue(any("dxcompiler.dll" in e for e in errors), errors)
            self.assertTrue(any("dxil.dll" in e for e in errors), errors)

    def test_merch_rejects_non_amd64_dxcompiler(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = self._make_merch_bundle(Path(tmp), dxc_machine=0xAA64)
            errors = MOD.verify_bundle_dir(bundle, app="merch")
            self.assertTrue(any("dxcompiler.dll" in e and "0x8664" in e for e in errors), errors)

    def test_merch_rejects_crt_import_in_dxcompiler_and_delay_import_in_dxil(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = self._make_merch_bundle(
                Path(tmp),
                dxc_imports=("KERNEL32.dll", "VCRUNTIME140.dll"),
                dxil_delay_imports=("MSVCP140.dll",),
            )
            errors = MOD.verify_bundle_dir(bundle, app="merch")
            self.assertTrue(any("dxcompiler.dll" in e and "VCRUNTIME140.dll" in e for e in errors), errors)
            self.assertTrue(any("dxil.dll" in e and "MSVCP140.dll" in e for e in errors), errors)


if __name__ == "__main__":
    unittest.main()
