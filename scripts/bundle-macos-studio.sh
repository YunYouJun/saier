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
BUILD_ONLY=0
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
    --build-only)
      BUILD_ONLY=1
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
    --notarize)
      MACOS_NOTARIZE=1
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
      echo "Usage: $0 [--release] [--open] [--no-build] [--build-only] [--zip] [--dmg] [--notarize] [--version <ver>]" >&2
      exit 2
      ;;
  esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
# shellcheck source=scripts/lib-macos-codesign.sh
source "$SCRIPT_DIR/lib-macos-codesign.sh"
cd "$REPO_ROOT"

for pc_dir in /opt/homebrew/lib/pkgconfig /usr/local/lib/pkgconfig; do
  if [[ -d "$pc_dir" ]] && [[ ":${PKG_CONFIG_PATH:-}:" != *":$pc_dir:"* ]]; then
    export PKG_CONFIG_PATH="${PKG_CONFIG_PATH:+$PKG_CONFIG_PATH:}$pc_dir"
  fi
done

if [[ -n "$VERSION_OVERRIDE" ]]; then
  VERSION="$VERSION_OVERRIDE"
else
  VERSION="$(sed -nE 's/^version = "([^"]+)"/\1/p' "$REPO_ROOT/Cargo.toml" | head -n 1)"
  VERSION="${VERSION:-0.1.0}"
fi

if [[ "$DO_BUILD" -eq 1 ]]; then
  SAIER_STUDIO_VERSION="$VERSION" cargo build -p saier-studio --features desktop ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}
fi

if [[ "$BUILD_ONLY" -eq 1 ]]; then
  echo "Completed macOS SDL3 Studio build (--build-only)."
  exit 0
fi

BUNDLE_SHORT_VERSION="$(saier_derive_bundle_short_version "$VERSION")"

BIN_PATH="$REPO_ROOT/target/$PROFILE/saier-studio"
if [[ ! -x "$BIN_PATH" ]]; then
  echo "Error: built binary not found at $BIN_PATH" >&2
  exit 1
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
  fi
done < <(otool -L "$MACOS_DIR/saier-studio" | tail -n +2 | awk '{print $1}' | grep -E '^(/opt/homebrew/|/usr/local/|@rpath/libSDL3)' || true)

if otool -L "$MACOS_DIR/saier-studio" | tail -n +2 | awk '{print $1}' | grep -qE '^(/opt/homebrew/|/usr/local/)'; then
  echo "Error: unresolved Homebrew/local dynamic library remains in $MACOS_DIR/saier-studio:" >&2
  otool -L "$MACOS_DIR/saier-studio" >&2
  exit 1
fi

TMP_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

ICON_BUNDLE="$REPO_ROOT/crates/saier-studio/assets/AppIcon.icon"

build_fallback_icns() {
  "$BIN_PATH" export-icon "$TMP_DIR/icon-1024.png"

  local iconset_dir="$TMP_DIR/AppIcon.iconset"
  mkdir -p "$iconset_dir"

  resize_icon() {
    local px="$1"
    local name="$2"
    sips -z "$px" "$px" "$TMP_DIR/icon-1024.png" --out "$iconset_dir/$name" >/dev/null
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
  cp "$TMP_DIR/icon-1024.png" "$iconset_dir/icon_512x512@2x.png"

  iconutil -c icns "$iconset_dir" -o "$RESOURCES_DIR/AppIcon.icns"
}

HAS_ASSET_CATALOG=0
if xcrun --find actool >/dev/null 2>&1 && [[ -d "$ICON_BUNDLE" ]]; then
  if xcrun actool "$ICON_BUNDLE" \
    --compile "$RESOURCES_DIR" \
    --output-format human-readable-text \
    --notices --warnings --errors \
    --app-icon AppIcon \
    --include-all-app-icons \
    --enable-on-demand-resources NO \
    --development-region en \
    --target-device mac \
    --minimum-deployment-target 13.0 \
    --platform macosx \
    --output-partial-info-plist "$TMP_DIR/assetcatalog-info.plist"; then
    if [[ -f "$RESOURCES_DIR/Assets.car" ]]; then
      HAS_ASSET_CATALOG=1
    fi
  else
    echo "actool could not compile .icon bundle on this Xcode version; falling back to AppIcon.icns"
  fi
  if [[ ! -f "$RESOURCES_DIR/AppIcon.icns" ]]; then
    build_fallback_icns
  fi
else
  build_fallback_icns
fi

ICON_NAME_PLIST=""
if [[ "$HAS_ASSET_CATALOG" -eq 1 ]]; then
  ICON_NAME_PLIST=$'  <key>CFBundleIconName</key>\n  <string>AppIcon</string>'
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
${ICON_NAME_PLIST}
  <key>CFBundleIdentifier</key>
  <string>fun.yunle.saier.sdl</string>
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
  <string>${BUNDLE_SHORT_VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${BUNDLE_SHORT_VERSION}</string>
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

/usr/libexec/PlistBuddy -c "Merge \"$SCRIPT_DIR/macos-document-types.plist\"" "$CONTENTS_DIR/Info.plist"
plutil -lint "$CONTENTS_DIR/Info.plist"
plutil -lint "$ZH_LPROJ_DIR/InfoPlist.strings"
plutil -lint "$EN_LPROJ_DIR/InfoPlist.strings"

CODESIGN_IDENTITY="${CODESIGN_IDENTITY:--}"
ENTITLEMENTS_PLIST="${ENTITLEMENTS_PLIST:-$SCRIPT_DIR/macos-entitlements.plist}"

saier_sign_app_bundle "$APP_DIR" "$CODESIGN_IDENTITY" "$ENTITLEMENTS_PLIST"

IS_DEV_SIGNED=0
if saier_is_developer_id_signing "$CODESIGN_IDENTITY"; then
  IS_DEV_SIGNED=1
fi

DO_NOTARIZE=0
if saier_should_notarize "$CODESIGN_IDENTITY"; then
  DO_NOTARIZE=1
  saier_notarize_and_staple_app "$APP_DIR" "$TMP_DIR"
fi

touch "$APP_DIR"
LSREGISTER="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
if [[ -x "$LSREGISTER" ]]; then
  "$LSREGISTER" -f "$APP_DIR" >/dev/null 2>&1 || true
fi
echo "Bundled macOS app at: $APP_DIR (signature: ${CODESIGN_IDENTITY}, notarized: ${DO_NOTARIZE})"

ARCH="$(uname -m)"
DIST_DIR="$REPO_ROOT/dist"
if [[ "$DO_ZIP" -eq 1 || "$DO_DMG" -eq 1 ]]; then
  mkdir -p "$DIST_DIR"
fi

if [[ "$DO_ZIP" -eq 1 ]]; then
  ZIP_PATH="$DIST_DIR/Saier-Studio-macos-${ARCH}.zip"
  rm -f "$ZIP_PATH"
  ditto -c -k --sequesterRsrc --keepParent "$APP_DIR" "$ZIP_PATH"
  if [[ "$IS_DEV_SIGNED" -eq 1 ]]; then
    saier_verify_packaged_zip "$ZIP_PATH" "$TMP_DIR" "$DO_NOTARIZE"
  fi
  echo "Packaged macOS zip at: $ZIP_PATH"
fi

if [[ "$DO_DMG" -eq 1 ]]; then
  DMG_PATH="$DIST_DIR/Saier-Studio-macos-${ARCH}.dmg"
  DMG_STAGE="$TMP_DIR/dmg-stage"
  rm -rf "$DMG_STAGE" "$DMG_PATH"
  mkdir -p "$DMG_STAGE"
  cp -R "$APP_DIR" "$DMG_STAGE/Saier.app"
  ln -s /Applications "$DMG_STAGE/Applications"
  hdiutil create -volname "Saier" -srcfolder "$DMG_STAGE" -ov -format ULFO "$DMG_PATH" >/dev/null
  saier_sign_dmg "$DMG_PATH" "$CODESIGN_IDENTITY"
  if [[ "$DO_NOTARIZE" -eq 1 ]]; then
    saier_notarize_and_staple_dmg "$DMG_PATH" "$TMP_DIR"
  fi
  if [[ "$IS_DEV_SIGNED" -eq 1 ]]; then
    saier_verify_packaged_dmg "$DMG_PATH" "$TMP_DIR" "$DO_NOTARIZE"
  fi
  echo "Packaged macOS dmg at: $DMG_PATH"
fi

saier_emit_verified_signing_status "$IS_DEV_SIGNED" "$DO_NOTARIZE"

if [[ "$DO_OPEN" -eq 1 ]]; then
  open "$APP_DIR"
fi
