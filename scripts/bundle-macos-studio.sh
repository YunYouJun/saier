#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Error: macOS .app bundling is only supported on Darwin." >&2
  exit 1
fi

for tool in sips iconutil plutil otool install_name_tool ditto hdiutil; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "Error: required macOS tool '$tool' was not found." >&2
    exit 1
  fi
done

PROFILE="debug"
CARGO_FLAGS=()
DO_BUILD=1
DO_OPEN=0
DO_ZIP=0
DO_DMG=0
VERSION_OVERRIDE=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --release)
      PROFILE="release"
      CARGO_FLAGS+=(--release)
      shift
      ;;
    --open)
      DO_OPEN=1
      shift
      ;;
    --no-build)
      DO_BUILD=0
      shift
      ;;
    --zip)
      DO_ZIP=1
      shift
      ;;
    --dmg)
      DO_DMG=1
      shift
      ;;
    --version)
      if [[ $# -lt 2 || -z "$2" ]]; then
        echo "Error: --version requires a value" >&2
        exit 2
      fi
      VERSION_OVERRIDE="$2"
      shift 2
      ;;
    *)
      echo "Unknown option: $1" >&2
      echo "Usage: $0 [--release] [--open] [--no-build] [--zip] [--dmg] [--version <ver>]" >&2
      exit 2
      ;;
  esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_ROOT"

for pc_dir in /opt/homebrew/lib/pkgconfig /usr/local/lib/pkgconfig; do
  if [[ -d "$pc_dir" ]] && [[ ":${PKG_CONFIG_PATH:-}:" != *":$pc_dir:"* ]]; then
    export PKG_CONFIG_PATH="${PKG_CONFIG_PATH:+$PKG_CONFIG_PATH:}$pc_dir"
  fi
done

if [[ "$DO_BUILD" -eq 1 ]]; then
  cargo build -p saier-studio --features desktop ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}
fi

BIN_PATH="$REPO_ROOT/target/$PROFILE/saier-studio"
if [[ ! -x "$BIN_PATH" ]]; then
  echo "Error: built binary not found at $BIN_PATH" >&2
  exit 1
fi

if [[ -n "$VERSION_OVERRIDE" ]]; then
  VERSION="$VERSION_OVERRIDE"
else
  VERSION="$(sed -nE 's/^version = "([^"]+)"/\1/p' "$REPO_ROOT/Cargo.toml" | head -n 1)"
  VERSION="${VERSION:-0.1.0}"
fi

APP_DIR="$REPO_ROOT/target/bundle/Saier.app"
CONTENTS_DIR="$APP_DIR/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
FRAMEWORKS_DIR="$CONTENTS_DIR/Frameworks"
RESOURCES_DIR="$CONTENTS_DIR/Resources"
ZH_LPROJ_DIR="$RESOURCES_DIR/zh-Hans.lproj"
EN_LPROJ_DIR="$RESOURCES_DIR/en.lproj"

rm -rf "$APP_DIR"
mkdir -p "$MACOS_DIR" "$FRAMEWORKS_DIR" "$ZH_LPROJ_DIR" "$EN_LPROJ_DIR"

cp "$BIN_PATH" "$MACOS_DIR/saier-studio"
chmod +x "$MACOS_DIR/saier-studio"

# Bundle any non-system dylibs (e.g. Homebrew SDL3) so Saier.app runs standalone without brew.
SDL_LIBDIR="$(pkg-config --variable=libdir sdl3 2>/dev/null || true)"
while IFS= read -r dep; do
  [[ -z "$dep" ]] && continue
  resolved="$dep"
  if [[ "$dep" == @rpath/* ]]; then
    lib_name="${dep#@rpath/}"
    for candidate_dir in "$SDL_LIBDIR" /opt/homebrew/lib /usr/local/lib; do
      if [[ -n "$candidate_dir" && -f "$candidate_dir/$lib_name" ]]; then
        resolved="$candidate_dir/$lib_name"
        break
      fi
    done
  fi
  if [[ -f "$resolved" ]]; then
    base_name="$(basename "$resolved")"
    cp -L "$resolved" "$FRAMEWORKS_DIR/$base_name"
    chmod 755 "$FRAMEWORKS_DIR/$base_name"
    install_name_tool -id "@executable_path/../Frameworks/$base_name" "$FRAMEWORKS_DIR/$base_name"
    install_name_tool -change "$dep" "@executable_path/../Frameworks/$base_name" "$MACOS_DIR/saier-studio"
    if command -v codesign >/dev/null 2>&1; then
      codesign --force --sign - "$FRAMEWORKS_DIR/$base_name"
    fi
  fi
done < <(otool -L "$MACOS_DIR/saier-studio" | tail -n +2 | awk '{print $1}' | grep -E '^(/opt/homebrew/|/usr/local/|@rpath/libSDL3)' || true)

if otool -L "$MACOS_DIR/saier-studio" | tail -n +2 | awk '{print $1}' | grep -qE '^(/opt/homebrew/|/usr/local/)'; then
  echo "Error: unresolved Homebrew/local dynamic library remains in $MACOS_DIR/saier-studio:" >&2
  otool -L "$MACOS_DIR/saier-studio" >&2
  exit 1
fi

cat > "$CONTENTS_DIR/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>Saier</string>
  <key>CFBundleExecutable</key>
  <string>saier-studio</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>fun.yunle.saier</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleLocalizations</key>
  <array>
    <string>zh-Hans</string>
    <string>en</string>
  </array>
  <key>CFBundleName</key>
  <string>Saier</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>LSHasLocalizedDisplayName</key>
  <true/>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
</dict>
</plist>
EOF

cat > "$ZH_LPROJ_DIR/InfoPlist.strings" <<'EOF'
"CFBundleName" = "云绘";
"CFBundleDisplayName" = "云绘";
EOF

cat > "$EN_LPROJ_DIR/InfoPlist.strings" <<'EOF'
"CFBundleName" = "Saier";
"CFBundleDisplayName" = "Saier";
EOF

TMP_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

"$BIN_PATH" export-icon "$TMP_DIR/icon-1024.png"

ICONSET_DIR="$TMP_DIR/AppIcon.iconset"
mkdir -p "$ICONSET_DIR"

resize_icon() {
  local px="$1"
  local name="$2"
  sips -z "$px" "$px" "$TMP_DIR/icon-1024.png" --out "$ICONSET_DIR/$name" >/dev/null
}

resize_icon 16 icon_16x16.png
resize_icon 32 icon_16x16@2x.png
resize_icon 32 icon_32x32.png
resize_icon 64 icon_32x32@2x.png
resize_icon 128 icon_128x128.png
resize_icon 256 icon_128x128@2x.png
resize_icon 256 icon_256x256.png
resize_icon 512 icon_256x256@2x.png
resize_icon 512 icon_512x512.png
cp "$TMP_DIR/icon-1024.png" "$ICONSET_DIR/icon_512x512@2x.png"

iconutil -c icns "$ICONSET_DIR" -o "$RESOURCES_DIR/AppIcon.icns"

plutil -lint "$CONTENTS_DIR/Info.plist"
plutil -lint "$ZH_LPROJ_DIR/InfoPlist.strings"
plutil -lint "$EN_LPROJ_DIR/InfoPlist.strings"

if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP_DIR"
fi

touch "$APP_DIR"
echo "Bundled macOS app at: $APP_DIR"

ARCH="$(uname -m)"
DIST_DIR="$REPO_ROOT/dist"
if [[ "$DO_ZIP" -eq 1 || "$DO_DMG" -eq 1 ]]; then
  mkdir -p "$DIST_DIR"
fi

if [[ "$DO_ZIP" -eq 1 ]]; then
  ZIP_PATH="$DIST_DIR/Saier-Studio-macos-${ARCH}.zip"
  rm -f "$ZIP_PATH"
  ditto -c -k --sequesterRsrc --keepParent "$APP_DIR" "$ZIP_PATH"
  echo "Packaged macOS zip at: $ZIP_PATH"
fi

if [[ "$DO_DMG" -eq 1 ]]; then
  DMG_PATH="$DIST_DIR/Saier-Studio-macos-${ARCH}.dmg"
  DMG_STAGE="$TMP_DIR/dmg-stage"
  mkdir -p "$DMG_STAGE"
  cp -R "$APP_DIR" "$DMG_STAGE/Saier.app"
  ln -s /Applications "$DMG_STAGE/Applications"
  rm -f "$DMG_PATH"
  hdiutil create -volname "Saier" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DMG_PATH" >/dev/null
  echo "Packaged macOS dmg at: $DMG_PATH"
fi

if [[ "$DO_OPEN" -eq 1 ]]; then
  open "$APP_DIR"
fi
