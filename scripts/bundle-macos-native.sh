#!/usr/bin/env bash
set -euo pipefail

# Keep profile and optional Google Drive OAuth values out of build tools and dependencies.
PROFILE_BASE64="${SAIER_MACOS_PROFILE_BASE64:-}"
GOOGLE_DRIVE_CLIENT_ID="${SAIER_GOOGLE_DRIVE_CLIENT_ID:-}"
GOOGLE_DRIVE_REDIRECT_URI="${SAIER_GOOGLE_DRIVE_REDIRECT_URI:-}"
unset SAIER_MACOS_PROFILE_BASE64 SAIER_GOOGLE_DRIVE_CLIENT_ID SAIER_GOOGLE_DRIVE_REDIRECT_URI

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Error: macOS native bundling is only supported on Darwin." >&2
  exit 1
fi

for tool in swift cargo sips iconutil plutil ditto hdiutil; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "Error: required tool '$tool' was not found." >&2
    exit 1
  fi
done

PROFILE="debug"
SWIFT_CONFIG="debug"
CARGO_FLAGS=()
DO_BUILD=1
BUILD_ONLY=0
DO_OPEN=0
DO_ZIP=0
DO_DMG=0
CANONICAL_NAME=0
VERSION_OVERRIDE=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --release)
      PROFILE="release"
      SWIFT_CONFIG="release"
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
    --canonical-name)
      CANONICAL_NAME=1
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
      echo "Usage: $0 [--release] [--open] [--no-build] [--build-only] [--zip] [--dmg] [--canonical-name] [--notarize] [--version <ver>]" >&2
      exit 2
      ;;
  esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
# shellcheck source=scripts/lib-macos-codesign.sh
source "$SCRIPT_DIR/lib-macos-codesign.sh"
cd "$REPO_ROOT"

if [[ -n "$VERSION_OVERRIDE" ]]; then
  VERSION="$VERSION_OVERRIDE"
else
  VERSION="$(sed -nE 's/^version = "([^"]+)"/\1/p' "$REPO_ROOT/Cargo.toml" | head -n 1)"
  VERSION="${VERSION:-0.1.0}"
fi

CARGO_TARGET_ROOT="${CARGO_TARGET_DIR:-}"
if [[ -z "$CARGO_TARGET_ROOT" ]]; then
  CARGO_TARGET_ROOT="$(cargo metadata --no-deps --format-version 1 2>/dev/null | sed -nE 's/.*"target_directory":"([^"]+)".*/\1/p' | head -n 1 || true)"
fi
CARGO_TARGET_ROOT="${CARGO_TARGET_ROOT:-$REPO_ROOT/target}"
FFI_LIB_DIR="$CARGO_TARGET_ROOT/$PROFILE"
export MACOSX_DEPLOYMENT_TARGET="15.0"

if [[ "$DO_BUILD" -eq 1 ]]; then
  SAIER_STUDIO_VERSION="$VERSION" cargo build -p saier-studio-ffi ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}
  SAIER_FFI_LIB_DIR="$FFI_LIB_DIR" swift build --package-path "$REPO_ROOT/apps/macos" -c "$SWIFT_CONFIG"
fi

if [[ "$BUILD_ONLY" -eq 1 ]]; then
  echo "Completed native macOS build (--build-only)."
  exit 0
fi

BUNDLE_SHORT_VERSION="$(saier_derive_bundle_short_version "$VERSION")"

SWIFT_BIN_DIR="$(SAIER_FFI_LIB_DIR="$FFI_LIB_DIR" swift build --package-path "$REPO_ROOT/apps/macos" -c "$SWIFT_CONFIG" --show-bin-path)"
BIN_PATH="$SWIFT_BIN_DIR/SaierMac"
if [[ ! -x "$BIN_PATH" ]]; then
  echo "Error: built Swift binary not found at $BIN_PATH" >&2
  exit 1
fi

APP_DIR="$CARGO_TARGET_ROOT/bundle/SaierNative.app"
CONTENTS_DIR="$APP_DIR/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"
ZH_LPROJ_DIR="$RESOURCES_DIR/zh-Hans.lproj"
EN_LPROJ_DIR="$RESOURCES_DIR/en.lproj"

rm -rf "$APP_DIR"
mkdir -p "$MACOS_DIR" "$ZH_LPROJ_DIR" "$EN_LPROJ_DIR"

cp "$BIN_PATH" "$MACOS_DIR/SaierMac"
chmod +x "$MACOS_DIR/SaierMac"

# Verify SaierMac linked libsaier_studio_ffi statically and references no local/Homebrew dylibs.
BAD_DYLIBS="$(otool -L "$MACOS_DIR/SaierMac" | tail -n +2 | awk '{print $1}' | grep -vE '^(/System/Library/|/usr/lib/|@executable_path/|@loader_path/|@rpath/)' || true)"
FFI_DYLIB="$(otool -L "$MACOS_DIR/SaierMac" | tail -n +2 | awk '{print $1}' | grep -E 'libsaier_studio_ffi\.dylib' || true)"
if [[ -n "$BAD_DYLIBS" || -n "$FFI_DYLIB" ]]; then
  echo "Error: unexpected dynamic library reference(s) detected in $MACOS_DIR/SaierMac:" >&2
  otool -L "$MACOS_DIR/SaierMac" >&2
  exit 1
fi

TMP_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

ICON_BUNDLE="$REPO_ROOT/crates/saier-studio/assets/AppIcon.icon"
BASE_PNG="$REPO_ROOT/crates/saier-studio/assets/app-icon-512.png"

build_fallback_icns() {
  if [[ ! -f "$BASE_PNG" ]]; then
    return 0
  fi
  local iconset_dir="$TMP_DIR/AppIcon.iconset"
  mkdir -p "$iconset_dir"

  resize_icon() {
    local px="$1"
    local name="$2"
    sips -z "$px" "$px" "$BASE_PNG" --out "$iconset_dir/$name" >/dev/null
  }

  resize_icon 16 icon_16x16.png
  resize_icon 32 icon_16x16@2x.png
  resize_icon 32 icon_32x32.png
  resize_icon 64 icon_32x32@2x.png
  resize_icon 128 icon_128x128.png
  resize_icon 256 icon_128x128@2x.png
  resize_icon 256 icon_256x256.png
  resize_icon 512 icon_256x256@2x.png
  cp "$BASE_PNG" "$iconset_dir/icon_512x512.png"
  resize_icon 1024 icon_512x512@2x.png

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
    --minimum-deployment-target 15.0 \
    --platform macosx \
    --output-partial-info-plist "$TMP_DIR/assetcatalog-info.plist"; then
    if [[ -f "$RESOURCES_DIR/Assets.car" ]]; then
      HAS_ASSET_CATALOG=1
    fi
  else
    echo "actool could not compile .icon bundle; falling back to AppIcon.icns"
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
  <string>SaierMac</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
${ICON_NAME_PLIST}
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
  <string>${BUNDLE_SHORT_VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${BUNDLE_SHORT_VERSION}</string>
  <key>LSHasLocalizedDisplayName</key>
  <true/>
  <key>LSMinimumSystemVersion</key>
  <string>15.0</string>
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
if [[ -n "$GOOGLE_DRIVE_CLIENT_ID" || -n "$GOOGLE_DRIVE_REDIRECT_URI" ]]; then
  SAIER_GOOGLE_DRIVE_CLIENT_ID="$GOOGLE_DRIVE_CLIENT_ID" \
  SAIER_GOOGLE_DRIVE_REDIRECT_URI="$GOOGLE_DRIVE_REDIRECT_URI" \
    python3 "$SCRIPT_DIR/macos-google-drive-plist.py" "$CONTENTS_DIR/Info.plist"
fi
plutil -lint "$CONTENTS_DIR/Info.plist"
plutil -lint "$ZH_LPROJ_DIR/InfoPlist.strings"
plutil -lint "$EN_LPROJ_DIR/InfoPlist.strings"

CODESIGN_IDENTITY="${CODESIGN_IDENTITY:--}"
ENTITLEMENTS_PLIST="${ENTITLEMENTS_PLIST:-$SCRIPT_DIR/macos-entitlements.plist}"
if [[ -n "$PROFILE_BASE64" || -n "${SAIER_MACOS_PROFILE:-}" ]]; then
  if ! saier_is_developer_id_signing "$CODESIGN_IDENTITY"; then
    echo "Error: the native sign-in profile requires Developer ID signing." >&2
    exit 1
  fi
  if [[ -n "$PROFILE_BASE64" ]]; then
    printf '%s' "$PROFILE_BASE64" | base64 -D > "$TMP_DIR/saier.provisionprofile"
    unset PROFILE_BASE64
    SAIER_MACOS_PROFILE="$TMP_DIR/saier.provisionprofile"
  fi
  security cms -D -i "$SAIER_MACOS_PROFILE" -o "$TMP_DIR/profile.plist"
  python3 "$SCRIPT_DIR/macos-account-entitlements.py" \
    "$TMP_DIR/profile.plist" "$CONTENTS_DIR/Info.plist" "$ENTITLEMENTS_PLIST" \
    "$REPO_ROOT/site/public/.well-known/apple-app-site-association" "$TMP_DIR/native-entitlements.plist"
  cp "$SAIER_MACOS_PROFILE" "$CONTENTS_DIR/embedded.provisionprofile"
  ENTITLEMENTS_PLIST="$TMP_DIR/native-entitlements.plist"
fi
ARCHIVE_SUFFIX=""
if [[ "$CODESIGN_IDENTITY" == "-" && "$CANONICAL_NAME" -eq 0 ]]; then
  ARCHIVE_SUFFIX="-adhoc"
fi

saier_sign_app_bundle "$APP_DIR" "$CODESIGN_IDENTITY" "$ENTITLEMENTS_PLIST"
if [[ -f "$CONTENTS_DIR/embedded.provisionprofile" ]]; then
  EXPECTED_TEAM="$(/usr/libexec/PlistBuddy -c 'Print :com.apple.developer.team-identifier' "$ENTITLEMENTS_PLIST")"
  SIGNATURE="$(codesign -dv --verbose=4 "$APP_DIR" 2>&1)"
  if ! grep -Fxq "TeamIdentifier=$EXPECTED_TEAM" <<< "$SIGNATURE" || ! grep -q '^Authority=Developer ID Application:' <<< "$SIGNATURE"; then
    echo "Error: the signing identity must be a Developer ID Application certificate for the profile team." >&2
    exit 1
  fi
fi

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
echo "Bundled native macOS app at: $APP_DIR (signature: ${CODESIGN_IDENTITY}, notarized: ${DO_NOTARIZE})"

ARCH="$(uname -m)"
DIST_DIR="$REPO_ROOT/dist"
if [[ "$DO_ZIP" -eq 1 || "$DO_DMG" -eq 1 ]]; then
  mkdir -p "$DIST_DIR"
fi

if [[ "$DO_ZIP" -eq 1 ]]; then
  ZIP_PATH="$DIST_DIR/Saier-Native-macos-${ARCH}${ARCHIVE_SUFFIX}.zip"
  ZIP_STAGE="$TMP_DIR/zip-stage"
  rm -rf "$ZIP_STAGE" "$ZIP_PATH"
  mkdir -p "$ZIP_STAGE"
  cp -R "$APP_DIR" "$ZIP_STAGE/Saier.app"
  ditto -c -k --sequesterRsrc --keepParent "$ZIP_STAGE/Saier.app" "$ZIP_PATH"
  if [[ "$IS_DEV_SIGNED" -eq 1 ]]; then
    saier_verify_packaged_zip "$ZIP_PATH" "$TMP_DIR" "$DO_NOTARIZE"
  fi
  echo "Packaged macOS native zip at: $ZIP_PATH"
fi

if [[ "$DO_DMG" -eq 1 ]]; then
  DMG_PATH="$DIST_DIR/Saier-Native-macos-${ARCH}${ARCHIVE_SUFFIX}.dmg"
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
  echo "Packaged macOS native dmg at: $DMG_PATH"
fi

saier_emit_verified_signing_status "$IS_DEV_SIGNED" "$DO_NOTARIZE"

if [[ ( "$DO_ZIP" -eq 1 || "$DO_DMG" -eq 1 ) && "$CODESIGN_IDENTITY" == "-" ]]; then
  echo "Note: ad-hoc signed archives are for local testing / unsigned MVP only; set CODESIGN_IDENTITY and Apple notary credentials for public distribution."
fi

if [[ "$DO_OPEN" -eq 1 ]]; then
  open "$APP_DIR"
fi
