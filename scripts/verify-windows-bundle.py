"""Static verifier for Windows native WinUI 3 bundles and headless CLI binaries.

Checks required assets (including App.xbf), forbidden leaked/bloated files,
GUI subsystem, embedded PerMonitorV2 & SxS WinRT manifests, PE import &
delay-load import tables (banning VCRUNTIME140 / MSVC redistributable DLLs),
and trimmed CsWinRT *WinRTTypeDetails metadata.

Usage:
    python scripts/verify-windows-bundle.py <bundle-dir-or-zip> [--aot]
    python scripts/verify-windows-bundle.py --cli-binary <exe-path>
    python scripts/verify-windows-bundle.py --cli-zip <zip-path>
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import re
import struct
import sys
import zipfile

FORBIDDEN_CRT_DLLS = frozenset({
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "vcruntime140d.dll",
    "msvcp140.dll",
    "msvcp140_1.dll",
    "msvcp140_2.dll",
    "msvcp140_atomic_wait.dll",
    "msvcp140_codecvt_ids.dll",
    "msvcp140d.dll",
    "concrt140.dll",
    "vcomp140.dll",
    "ucrtbased.dll",
})

# Built-in Windows 10 19041+ System32 DLLs legitimately imported by WinUI 3,
# .NET 10 runtime, DX12, and Rust Win32 bindings.
WINDOWS_10_SYSTEM32_ALLOWLIST = frozenset({
    "advapi32.dll",
    "bcp47langs.dll",
    "bcp47mrm.dll",
    "bcrypt.dll",
    "bcryptprimitives.dll",
    "cabinet.dll",
    "cfgmgr32.dll",
    "combase.dll",
    "comctl32.dll",
    "comdlg32.dll",
    "coremessaging.dll",
    "crypt32.dll",
    "d2d1.dll",
    "d3d9.dll",
    "d3d11.dll",
    "d3d12.dll",
    "d3dcompiler_47.dll",
    "dbghelp.dll",
    "dcomp.dll",
    "dwmapi.dll",
    "dwrite.dll",
    "dxcore.dll",
    "dxgi.dll",
    "elscore.dll",
    "gdi32.dll",
    "gdiplus.dll",
    "hid.dll",
    "imm32.dll",
    "iphlpapi.dll",
    "kernel32.dll",
    "kernelbase.dll",
    "mscms.dll",
    "mscoree.dll",
    "ncrypt.dll",
    "ninput.dll",
    "normaliz.dll",
    "ntdll.dll",
    "ntmarta.dll",
    "ole32.dll",
    "oleaut32.dll",
    "pdh.dll",
    "powrprof.dll",
    "profapi.dll",
    "propsys.dll",
    "psapi.dll",
    "rometadata.dll",
    "rpcrt4.dll",
    "sechost.dll",
    "secur32.dll",
    "setupapi.dll",
    "shcore.dll",
    "shell32.dll",
    "shlwapi.dll",
    "sspicli.dll",
    "uiautomationcore.dll",
    "urlmon.dll",
    "user32.dll",
    "userenv.dll",
    "usp10.dll",
    "uxtheme.dll",
    "version.dll",
    "windowscodecs.dll",
    "winhttp.dll",
    "wininet.dll",
    "winmm.dll",
    "winspool.drv",
    "wintrust.dll",
    "ws2_32.dll",
    "wtsapi32.dll",
    "xmllite.dll",
})

REQUIRED_COMMON_FILES = (
    "SaierWin.exe",
    "SaierWin.pri",
    "App.xbf",
    "MainWindow.xbf",
    "saier_studio_ffi.dll",
    "AppIcon.ico",
    "AppLogo.png",
    "README.txt",
    "Microsoft.WindowsAppRuntime.dll",
    "Microsoft.ui.xaml.dll",
)

REQUIRED_TRIMMED_ONLY_FILES = (
    "SaierWin.dll",
    "coreclr.dll",
)

FORBIDDEN_BUNDLE_FILES = (
    "createdump.exe",
    "Microsoft.Windows.Widgets.dll",
    "Microsoft.Windows.AI.Text.dll",
    "msquic.dll",
)

REQUIRED_CSWINRT_TYPES = (
    "App",
    "MainWindow",
    "LayerRowViewModel",
)

APP_PROFILES = {
    "studio": {
        "exe_name": "SaierWin.exe",
        "dll_name": "SaierWin.dll",
        "deps_name": "saierwin.deps.json",
        "vtable_marker": b"WinRT.SaierWinVtableClasses",
        "required_common": REQUIRED_COMMON_FILES,
        "required_trimmed": REQUIRED_TRIMMED_ONLY_FILES,
        "cswinrt_types": REQUIRED_CSWINRT_TYPES,
    },
    "merch": {
        "exe_name": "SaierMerchWin.exe",
        "dll_name": "SaierMerchWin.dll",
        "deps_name": "saiermerchwin.deps.json",
        "vtable_marker": b"WinRT.SaierMerchWinVtableClasses",
        "required_common": (
            "SaierMerchWin.exe",
            "SaierMerchWin.pri",
            "App.xbf",
            "MainWindow.xbf",
            "saier_merch_ffi.dll",
            "dxcompiler.dll",
            "dxil.dll",
            "LICENSE-DXC-MS.txt",
            "LICENSE-DXC-LLVM.txt",
            "AppIcon.ico",
            "AppLogo.png",
            "README.txt",
            "Microsoft.WindowsAppRuntime.dll",
            "Microsoft.ui.xaml.dll",
            "Assets/DemoArt/yun-alpha-compressed.webp",
            "Assets/DemoArt/yun-good-alpha-compressed.png",
            "Assets/DemoArt/yun-good-with-bg.jpg",
        ),
        "required_trimmed": (
            "SaierMerchWin.dll",
            "coreclr.dll",
        ),
        "cswinrt_types": (
            "App",
            "MainWindow",
            "TemplateSilhouetteBadge",
            "MerchSession",
        ),
    },
}

_MANIFEST_RE = re.compile(rb"<assembly\b[\s\S]*?</assembly>")
_MANIFEST_FILE_RE = re.compile(r'file\s+name="([^"]+)"')


def _pe_header_info(data: bytes) -> tuple[int, int, int, list[tuple[int, int, int]]]:
    """Parse PE header and return (subsystem, dd_offset, data_dir_count, sections)."""
    if len(data) < 0x40 or data[:2] != b"MZ":
        raise ValueError("Not a valid MZ/PE executable")
    pe_off = struct.unpack_from("<I", data, 0x3C)[0]
    if pe_off + 24 > len(data) or data[pe_off : pe_off + 4] != b"PE\0\0":
        raise ValueError("Invalid PE signature")
    num_sec = struct.unpack_from("<H", data, pe_off + 6)[0]
    opt_size = struct.unpack_from("<H", data, pe_off + 20)[0]
    opt_off = pe_off + 24
    if opt_off + opt_size > len(data) or opt_size < 96:
        raise ValueError("Truncated PE optional header")
    magic = struct.unpack_from("<H", data, opt_off)[0]
    if magic == 0x20B:  # PE32+
        dd_off = opt_off + 112
        rva_count_off = opt_off + 108
    elif magic == 0x10B:  # PE32
        dd_off = opt_off + 96
        rva_count_off = opt_off + 92
    else:
        raise ValueError(f"Unsupported PE optional header magic: {hex(magic)}")
    subsystem = struct.unpack_from("<H", data, opt_off + 68)[0]
    dd_count = struct.unpack_from("<I", data, rva_count_off)[0]
    sec_off = opt_off + opt_size
    sections: list[tuple[int, int, int]] = []
    for i in range(num_sec):
        s = sec_off + i * 40
        if s + 40 > len(data):
            raise ValueError("Truncated PE section table")
        vsize, vrva, rsize, rptr = struct.unpack_from("<IIII", data, s + 8)
        sections.append((vrva, max(vsize, rsize), rptr))
    return subsystem, dd_off, dd_count, sections


def _rva_to_off(sections: list[tuple[int, int, int]], rva: int) -> int | None:
    for vrva, sz, rptr in sections:
        if vrva <= rva < vrva + sz:
            return rptr + (rva - vrva)
    return None


def _read_cstr(data: bytes, offset: int) -> str:
    end = data.find(b"\0", offset)
    if end == -1:
        end = len(data)
    return data[offset:end].decode("ascii", errors="replace")


def parse_pe_machine(data: bytes) -> int:
    """Parse COFF Machine field from a PE header (e.g. 0x8664 for AMD64)."""
    if len(data) < 0x40 or data[:2] != b"MZ":
        raise ValueError("Not a valid MZ/PE executable")
    pe_off = struct.unpack_from("<I", data, 0x3C)[0]
    if pe_off + 6 > len(data) or data[pe_off : pe_off + 4] != b"PE\0\0":
        raise ValueError("Invalid PE signature")
    return struct.unpack_from("<H", data, pe_off + 4)[0]


def parse_pe_subsystem(data: bytes) -> int:
    subsystem, _, _, _ = _pe_header_info(data)
    return subsystem


def parse_pe_imports(data: bytes) -> tuple[list[str], list[str]]:
    """Return (standard_imports, delay_load_imports) for a PE32/PE32+ image."""
    _, dd_off, dd_count, sections = _pe_header_info(data)

    def _read_table(dir_index: int, stride: int, name_field_idx: int) -> list[str]:
        if dir_index >= dd_count or dd_off + (dir_index + 1) * 8 > len(data):
            return []
        rva, _size = struct.unpack_from("<II", data, dd_off + dir_index * 8)
        if rva == 0:
            return []
        off = _rva_to_off(sections, rva)
        if off is None:
            return []
        names: list[str] = []
        fmt = "<" + ("I" * (stride // 4))
        while off + stride <= len(data):
            fields = struct.unpack_from(fmt, data, off)
            name_rva = fields[name_field_idx]
            if name_rva == 0:
                break
            noff = _rva_to_off(sections, name_rva)
            if noff is not None and noff < len(data):
                names.append(_read_cstr(data, noff))
            off += stride
        return names

    imports = _read_table(dir_index=1, stride=20, name_field_idx=3)
    delay_imports = _read_table(dir_index=13, stride=32, name_field_idx=1)
    return imports, delay_imports


def extract_embedded_manifest(data: bytes) -> str | None:
    match = _MANIFEST_RE.search(data)
    if not match:
        return None
    return match.group(0).decode("utf-8", errors="replace")


def _check_pe_dependencies(
    rel_name: str,
    data: bytes,
    bundled_basenames_lower: set[str],
    errors: list[str],
) -> None:
    try:
        imports, delay_imports = parse_pe_imports(data)
    except ValueError as exc:
        errors.append(f"{rel_name}: failed to parse PE imports: {exc}")
        return

    for kind, dlls in (("import", imports), ("delay-load import", delay_imports)):
        for dll in dlls:
            dl = dll.lower()
            if dl in FORBIDDEN_CRT_DLLS:
                errors.append(
                    f"{rel_name}: forbidden VC++ redistributable/CRT {kind} '{dll}' "
                    "(build Rust binaries with -C target-feature=+crt-static)"
                )
            elif dl in bundled_basenames_lower or dl.startswith(("api-ms-", "ext-ms-")):
                continue
            elif dl in WINDOWS_10_SYSTEM32_ALLOWLIST:
                continue
            else:
                errors.append(
                    f"{rel_name}: unexpected external {kind} '{dll}' "
                    "(not bundled and not in Windows 10 System32 allowlist)"
                )


def verify_bundle_entries(
    file_sizes: dict[str, int],
    read_file,
    *,
    aot: bool = False,
    app: str = "studio",
) -> list[str]:
    """Validate a WinUI 3 bundle from a normalized {rel_posix_path: byte_size} map."""
    if app not in APP_PROFILES:
        raise ValueError(f"Unknown app profile '{app}', expected one of: {', '.join(APP_PROFILES)}")
    profile = APP_PROFILES[app]
    exe_name = profile["exe_name"]
    dll_name = profile["dll_name"]
    deps_name = profile["deps_name"]

    errors: list[str] = []
    lower_map = {k.lower(): k for k in file_sizes}
    basenames_lower = {os.path.basename(k).lower() for k in file_sizes}

    required = list(profile["required_common"])
    if not aot:
        required.extend(profile["required_trimmed"])

    for req in required:
        key = lower_map.get(req.lower())
        if key is None:
            errors.append(f"Missing required bundle file: {req}")
        elif file_sizes[key] <= 0:
            errors.append(f"Required bundle file is empty: {req}")

    for path in sorted(file_sizes):
        if path.lower().endswith(".pdb"):
            errors.append(f"Debug symbol PDB leaked into bundle: {path}")

    for forbidden in FORBIDDEN_BUNDLE_FILES:
        if forbidden.lower() in lower_map:
            errors.append(f"Forbidden bloated/debug file present in bundle: {forbidden}")

    deps_key = lower_map.get(deps_name)
    if deps_key is not None:
        deps_text = read_file(deps_key).decode("utf-8", errors="replace")
        if "msquic.dll" in deps_text.lower():
            errors.append(f"Unexpected msquic.dll reference remained in {deps_key}")

    exe_key = lower_map.get(exe_name.lower())
    if exe_key is not None and file_sizes[exe_key] > 0:
        exe_data = read_file(exe_key)
        try:
            subsystem = parse_pe_subsystem(exe_data)
            if subsystem != 2:
                errors.append(
                    f"{exe_name} subsystem is {subsystem}, expected 2 (Windows GUI)"
                )
        except ValueError as exc:
            errors.append(f"{exe_name}: invalid PE header: {exc}")

        manifest = extract_embedded_manifest(exe_data)
        if manifest is None:
            errors.append(f"{exe_name} is missing an embedded XML application manifest")
        else:
            if "PerMonitorV2" not in manifest:
                errors.append(
                    f"{exe_name} embedded manifest is missing PerMonitorV2 DPI awareness"
                )
            for ref in sorted(set(_MANIFEST_FILE_RE.findall(manifest))):
                if ref.lower() not in basenames_lower:
                    errors.append(
                        f"SxS manifest references missing file in bundle: {ref}"
                    )

    for rel_path in sorted(file_sizes):
        if rel_path.lower().endswith((".exe", ".dll")) and file_sizes[rel_path] > 0:
            pe_bytes = read_file(rel_path)
            _check_pe_dependencies(rel_path, pe_bytes, basenames_lower, errors)
            if app == "merch" and os.path.basename(rel_path).lower() in {"dxcompiler.dll", "dxil.dll"}:
                try:
                    machine = parse_pe_machine(pe_bytes)
                    if machine != 0x8664:
                        errors.append(
                            f"{rel_path}: expected AMD64 PE machine (0x8664), got {hex(machine)}"
                        )
                except ValueError as exc:
                    errors.append(f"{rel_path}: invalid PE machine header: {exc}")

    if not aot:
        dll_key = lower_map.get(dll_name.lower())
        if dll_key is not None and file_sizes[dll_key] > 0:
            dll_data = read_file(dll_key)
            if profile["vtable_marker"] not in dll_data:
                errors.append(
                    f"{dll_name} is missing {profile['vtable_marker'].decode('ascii')} metadata"
                )
            for type_name in profile["cswinrt_types"]:
                pattern = rb"[A-Za-z0-9_]+" + re.escape(type_name.encode("ascii")) + rb"WinRTTypeDetails"
                if not re.search(pattern, dll_data):
                    errors.append(
                        f"{dll_name} is missing CsWinRT vtable metadata for '{type_name}' "
                        f"(expected *{type_name}WinRTTypeDetails — ensure the class is marked partial)"
                    )

    return errors


def verify_bundle_dir(bundle_dir: Path, *, aot: bool = False, app: str = "studio") -> list[str]:
    if not bundle_dir.is_dir():
        return [f"Bundle directory does not exist: {bundle_dir}"]
    file_sizes: dict[str, int] = {}
    for item in bundle_dir.rglob("*"):
        if item.is_file():
            rel = item.relative_to(bundle_dir).as_posix()
            file_sizes[rel] = item.stat().st_size
    return verify_bundle_entries(
        file_sizes,
        lambda rel: (bundle_dir / rel).read_bytes(),
        aot=aot,
        app=app,
    )


def verify_bundle_zip(zip_path: Path, *, aot: bool = False, app: str = "studio") -> list[str]:
    if not zip_path.is_file():
        return [f"Bundle zip does not exist: {zip_path}"]
    with zipfile.ZipFile(zip_path, "r") as zf:
        file_sizes: dict[str, int] = {}
        for info in zf.infolist():
            if not info.is_dir():
                rel = info.filename.replace("\\", "/").lstrip("./")
                file_sizes[rel] = info.file_size
        return verify_bundle_entries(
            file_sizes,
            lambda rel: zf.read(rel),
            aot=aot,
            app=app,
        )


def verify_cli_binary_bytes(name: str, data: bytes) -> list[str]:
    errors: list[str] = []
    try:
        parse_pe_subsystem(data)
    except ValueError as exc:
        return [f"{name}: invalid PE binary: {exc}"]
    _check_pe_dependencies(name, data, set(), errors)
    return errors


def verify_cli_binary(exe_path: Path) -> list[str]:
    if not exe_path.is_file():
        return [f"CLI binary does not exist: {exe_path}"]
    return verify_cli_binary_bytes(exe_path.name, exe_path.read_bytes())


def verify_cli_zip(zip_path: Path) -> list[str]:
    if not zip_path.is_file():
        return [f"CLI zip does not exist: {zip_path}"]
    with zipfile.ZipFile(zip_path, "r") as zf:
        matches = [
            info
            for info in zf.infolist()
            if not info.is_dir() and os.path.basename(info.filename).lower() == "saier-studio.exe"
        ]
        if not matches:
            return [f"CLI zip does not contain saier-studio.exe: {zip_path}"]
        return verify_cli_binary_bytes(matches[0].filename, zf.read(matches[0].filename))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--cli-binary", type=Path, help="Verify a standalone saier-studio.exe CLI binary")
    mode.add_argument("--cli-zip", type=Path, help="Verify saier-studio.exe inside a CLI zip archive")
    parser.add_argument("target", nargs="?", type=Path, help="WinUI 3 bundle directory or zip archive")
    parser.add_argument("--app", choices=tuple(APP_PROFILES), default="studio", help="Target app bundle profile")
    parser.add_argument("--aot", action="store_true", help="Verify an experimental NativeAOT bundle")
    args = parser.parse_args(argv)

    if args.cli_binary is not None:
        errors = verify_cli_binary(args.cli_binary)
        label = str(args.cli_binary)
    elif args.cli_zip is not None:
        errors = verify_cli_zip(args.cli_zip)
        label = str(args.cli_zip)
    elif args.target is not None:
        if args.target.is_dir():
            errors = verify_bundle_dir(args.target, aot=args.aot, app=args.app)
        else:
            errors = verify_bundle_zip(args.target, aot=args.aot, app=args.app)
        label = str(args.target)
    else:
        parser.error("Provide a bundle directory/zip, --cli-binary, or --cli-zip")
        return 2

    if errors:
        print(f"Windows bundle verification FAILED for {label} ({len(errors)} issue(s)):", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(f"Windows bundle verification PASSED for {label}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
