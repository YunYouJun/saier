#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ADDON_DIR="$ROOT_DIR/addons/blender-saier-bridge"
OUT_DIR="$ROOT_DIR/dist"
OUT_ZIP="$OUT_DIR/saier-studio-blender-bridge.zip"

mkdir -p "$OUT_DIR"
rm -f "$OUT_ZIP"

python3 - <<PY
import os
import zipfile

addon_dir = "$ADDON_DIR"
out_zip = "$OUT_ZIP"
root_folder = "saier_studio_bridge"

with zipfile.ZipFile(out_zip, "w", zipfile.ZIP_DEFLATED) as zf:
    for dirpath, dirnames, filenames in os.walk(addon_dir):
        dirnames[:] = [d for d in dirnames if d != "__pycache__"]
        for fname in sorted(filenames):
            if fname.endswith((".pyc", ".pyo")) or fname == ".DS_Store":
                continue
            full = os.path.join(dirpath, fname)
            rel = os.path.relpath(full, addon_dir)
            zf.write(full, os.path.join(root_folder, rel))

print(f"Packaged Blender extension: {out_zip}")
PY
