#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Error: macOS bundling is only supported on Darwin." >&2
  exit 1
fi

for tool in swift cargo sips iconutil plutil ditto otool vtool codesign hdiutil; do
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
VERSION_STRIPPED="${VERSION#merch-v}"
SHORT_VERSION="$(saier_derive_bundle_short_version "$VERSION_STRIPPED")"

CARGO_TARGET_ROOT="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
FFI_LIB_DIR="$CARGO_TARGET_ROOT/$PROFILE"
export MACOSX_DEPLOYMENT_TARGET="15.0"

if [[ "$DO_BUILD" -eq 1 ]]; then
  echo "==> Building saier-merch-ffi ($PROFILE)"
  cargo build -p saier-merch-ffi ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}
  echo "==> Building SaierMerchApp ($SWIFT_CONFIG)"
  SAIER_MERCH_FFI_LIB_DIR="$FFI_LIB_DIR" swift build --package-path "$REPO_ROOT/apps/merch-apple" -c "$SWIFT_CONFIG"
fi

if [[ "$BUILD_ONLY" -eq 1 ]]; then
  echo "Completed YunMerch macOS build (--build-only)."
  exit 0
fi

SWIFT_BIN_DIR="$(SAIER_MERCH_FFI_LIB_DIR="$FFI_LIB_DIR" swift build --package-path "$REPO_ROOT/apps/merch-apple" -c "$SWIFT_CONFIG" --show-bin-path)"
BIN_PATH="$SWIFT_BIN_DIR/SaierMerchApp"
if [[ ! -x "$BIN_PATH" ]]; then
  echo "Error: built binary not found at $BIN_PATH" >&2
  exit 1
fi

APP_DIR="$CARGO_TARGET_ROOT/bundle/YunMerch.app"
CONTENTS_DIR="$APP_DIR/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"
ZH_LPROJ_DIR="$RESOURCES_DIR/zh-Hans.lproj"
EN_LPROJ_DIR="$RESOURCES_DIR/en.lproj"

rm -rf "$APP_DIR"
mkdir -p "$MACOS_DIR" "$ZH_LPROJ_DIR" "$EN_LPROJ_DIR"

cp "$BIN_PATH" "$MACOS_DIR/SaierMerchApp"
chmod +x "$MACOS_DIR/SaierMerchApp"

# Stamp the actual macOS SDK version onto the SwiftPM Mach-O binary so macOS 26/27
# enables native Liquid Glass system chrome instead of Sequoia compatibility mode.
MACOS_SDK_VER="$(xcrun --show-sdk-version --sdk macosx)"
xcrun vtool -set-build-version macos 15.0 "$MACOS_SDK_VER" -replace -output "$MACOS_DIR/SaierMerchApp" "$MACOS_DIR/SaierMerchApp"
otool -l "$MACOS_DIR/SaierMerchApp" | grep -A 4 LC_BUILD_VERSION || true

# Copy SwiftPM resource bundles (e.g. bundled XiaoYun demo illustrations).
for bundle in "$SWIFT_BIN_DIR"/*.bundle; do
  if [[ -d "$bundle" ]]; then
    cp -R "$bundle" "$RESOURCES_DIR/"
  fi
done

# Ensure libsaier_merch_ffi was statically linked and no unexpected dylibs slipped in.
BAD_DYLIBS="$(otool -L "$MACOS_DIR/SaierMerchApp" | tail -n +2 | awk '{print $1}' | grep -vE '^(/System/Library/|/usr/lib/|@executable_path/|@loader_path/|@rpath/)' || true)"
FFI_DYLIB="$(otool -L "$MACOS_DIR/SaierMerchApp" | tail -n +2 | awk '{print $1}' | grep -E 'libsaier_merch_ffi\.dylib' || true)"
if [[ -n "$BAD_DYLIBS" || -n "$FFI_DYLIB" ]]; then
  echo "Error: unexpected dynamic library reference(s) detected:" >&2
  otool -L "$MACOS_DIR/SaierMerchApp" >&2
  exit 1
fi

TMP_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

ICON_BUNDLE="$REPO_ROOT/crates/saier-merch-core/assets/AppIcon.icon"
BASE_PNG="$REPO_ROOT/crates/saier-merch-core/assets/app-icon-512.png"

build_fallback_icns() {
  if [[ ! -f "$BASE_PNG" ]]; then
    return 0
  fi
  local iconset_dir="$TMP_DIR/AppIcon.iconset"
  mkdir -p "$iconset_dir"
  for spec in "16:icon_16x16.png" "32:icon_16x16@2x.png" "32:icon_32x32.png" "64:icon_32x32@2x.png" "128:icon_128x128.png" "256:icon_128x128@2x.png" "256:icon_256x256.png" "512:icon_256x256@2x.png" "512:icon_512x512.png" "1024:icon_512x512@2x.png"; do
    local px="${spec%%:*}"
    local name="${spec##*:}"
    sips -z "$px" "$px" "$BASE_PNG" --out "$iconset_dir/$name" >/dev/null
  done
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

cat > "$ZH_LPROJ_DIR/InfoPlist.strings" <<'EOF'
CFBundleDisplayName = "云打样";
CFBundleName = "云打样";
EOF

cat > "$EN_LPROJ_DIR/InfoPlist.strings" <<'EOF'
CFBundleDisplayName = "YunMerch";
CFBundleName = "YunMerch";
EOF

cat > "$CONTENTS_DIR/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>YunMerch</string>
  <key>CFBundleExecutable</key>
  <string>SaierMerchApp</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
${ICON_NAME_PLIST}
  <key>CFBundleIdentifier</key>
  <string>fun.yunle.saier.merch</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleLocalizations</key>
  <array>
    <string>zh-Hans</string>
    <string>en</string>
  </array>
  <key>CFBundleName</key>
  <string>YunMerch</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${SHORT_VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${SHORT_VERSION}</string>
  <key>LSHasLocalizedDisplayName</key>
  <true/>
  <key>LSMinimumSystemVersion</key>
  <string>15.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key>
      <string>YunMerch Project</string>
      <key>CFBundleTypeRole</key>
      <string>Editor</string>
      <key>LSHandlerRank</key>
      <string>Owner</string>
      <key>LSItemContentTypes</key>
      <array>
        <string>fun.yunle.saier.merch</string>
      </array>
    </dict>
  </array>
  <key>UTExportedTypeDeclarations</key>
  <array>
    <dict>
      <key>UTTypeIdentifier</key>
      <string>fun.yunle.saier.merch</string>
      <key>UTTypeDescription</key>
      <string>YunMerch Project</string>
      <key>UTTypeConformsTo</key>
      <array>
        <string>public.zip-archive</string>
      </array>
      <key>UTTypeTagSpecification</key>
      <dict>
        <key>public.filename-extension</key>
        <array>
          <string>saiermerch</string>
        </array>
      </dict>
    </dict>
  </array>
</dict>
</plist>
EOF

plutil -lint "$CONTENTS_DIR/Info.plist"
plutil -lint "$ZH_LPROJ_DIR/InfoPlist.strings"
plutil -lint "$EN_LPROJ_DIR/InfoPlist.strings"

CODESIGN_IDENTITY="${CODESIGN_IDENTITY:--}"
ENTITLEMENTS_PLIST="${ENTITLEMENTS_PLIST:-$SCRIPT_DIR/macos-entitlements.plist}"
ARCHIVE_SUFFIX=""
if [[ "$CODESIGN_IDENTITY" == "-" && "$CANONICAL_NAME" -eq 0 ]]; then
  ARCHIVE_SUFFIX="-adhoc"
fi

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

echo "==> Bundled $APP_DIR (signature: ${CODESIGN_IDENTITY}, notarized: ${DO_NOTARIZE})"

ARCH="$(uname -m)"
DIST_DIR="$REPO_ROOT/dist"
if [[ "$DO_ZIP" -eq 1 || "$DO_DMG" -eq 1 ]]; then
  mkdir -p "$DIST_DIR"
fi

if [[ "$DO_ZIP" -eq 1 ]]; then
  ZIP_PATH="$DIST_DIR/YunMerch-macos-${ARCH}${ARCHIVE_SUFFIX}.zip"
  ZIP_STAGE="$TMP_DIR/zip-stage"
  rm -rf "$ZIP_STAGE" "$ZIP_PATH"
  mkdir -p "$ZIP_STAGE"
  cp -R "$APP_DIR" "$ZIP_STAGE/YunMerch.app"
  ditto -c -k --sequesterRsrc --keepParent "$ZIP_STAGE/YunMerch.app" "$ZIP_PATH"
  if [[ "$IS_DEV_SIGNED" -eq 1 ]]; then
    saier_verify_packaged_zip "$ZIP_PATH" "$TMP_DIR" "$DO_NOTARIZE"
  fi
  echo "==> Packaged $ZIP_PATH"
fi

if [[ "$DO_DMG" -eq 1 ]]; then
  DMG_PATH="$DIST_DIR/YunMerch-macos-${ARCH}${ARCHIVE_SUFFIX}.dmg"
  DMG_STAGE="$TMP_DIR/dmg-stage"
  rm -rf "$DMG_STAGE" "$DMG_PATH"
  mkdir -p "$DMG_STAGE"
  cp -R "$APP_DIR" "$DMG_STAGE/YunMerch.app"
  ln -s /Applications "$DMG_STAGE/Applications"
  hdiutil create -volname "YunMerch" -srcfolder "$DMG_STAGE" -ov -format ULFO "$DMG_PATH" >/dev/null
  saier_sign_dmg "$DMG_PATH" "$CODESIGN_IDENTITY"
  if [[ "$DO_NOTARIZE" -eq 1 ]]; then
    saier_notarize_and_staple_dmg "$DMG_PATH" "$TMP_DIR"
  fi
  if [[ "$IS_DEV_SIGNED" -eq 1 ]]; then
    saier_verify_packaged_dmg "$DMG_PATH" "$TMP_DIR" "$DO_NOTARIZE"
  fi
  echo "==> Packaged $DMG_PATH"
fi

saier_emit_verified_signing_status "$IS_DEV_SIGNED" "$DO_NOTARIZE"

if [[ ( "$DO_ZIP" -eq 1 || "$DO_DMG" -eq 1 ) && "$CODESIGN_IDENTITY" == "-" ]]; then
  echo "Note: ad-hoc signed archives are for local testing / unsigned MVP only; set CODESIGN_IDENTITY and Apple notary credentials for public distribution."
fi

if [[ "$DO_OPEN" -eq 1 ]]; then
  open "$APP_DIR"
fi
