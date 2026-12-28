#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Error: macOS bundling is only supported on Darwin." >&2
  exit 1
fi

for tool in swift cargo sips iconutil plutil ditto otool vtool codesign; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "Error: required tool '$tool' was not found." >&2
    exit 1
  fi
done

PROFILE="debug"
SWIFT_CONFIG="debug"
CARGO_FLAGS=()
DO_BUILD=1
DO_OPEN=0
DO_ZIP=0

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
    --zip)
      DO_ZIP=1
      shift
      ;;
    *)
      echo "Unknown option: $1" >&2
      echo "Usage: $0 [--release] [--open] [--no-build] [--zip]" >&2
      exit 2
      ;;
  esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_ROOT"

VERSION="$(sed -nE 's/^version = "([^"]+)"/\1/p' "$REPO_ROOT/Cargo.toml" | head -n 1)"
VERSION="${VERSION:-0.1.0}"
SHORT_VERSION="$(echo "$VERSION" | sed -E 's/-.*$//')"

CARGO_TARGET_ROOT="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
FFI_LIB_DIR="$CARGO_TARGET_ROOT/$PROFILE"
export MACOSX_DEPLOYMENT_TARGET="15.0"

if [[ "$DO_BUILD" -eq 1 ]]; then
  echo "==> Building saier-merch-ffi ($PROFILE)"
  cargo build -p saier-merch-ffi ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}
  echo "==> Building SaierMerchApp ($SWIFT_CONFIG)"
  SAIER_MERCH_FFI_LIB_DIR="$FFI_LIB_DIR" swift build --package-path "$REPO_ROOT/apps/merch-apple" -c "$SWIFT_CONFIG"
fi

SWIFT_BIN_DIR="$(SAIER_MERCH_FFI_LIB_DIR="$FFI_LIB_DIR" swift build --package-path "$REPO_ROOT/apps/merch-apple" -c "$SWIFT_CONFIG" --show-bin-path)"
BIN_PATH="$SWIFT_BIN_DIR/SaierMerchApp"
if [[ ! -x "$BIN_PATH" ]]; then
  echo "Error: built binary not found at $BIN_PATH" >&2
  exit 1
fi

APP_DIR="$CARGO_TARGET_ROOT/bundle/SaierMerch.app"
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

BASE_PNG="$REPO_ROOT/crates/saier-studio/assets/app-icon-512.png"
if [[ -f "$BASE_PNG" ]]; then
  ICONSET_DIR="$TMP_DIR/AppIcon.iconset"
  mkdir -p "$ICONSET_DIR"
  for spec in "16:icon_16x16.png" "32:icon_16x16@2x.png" "32:icon_32x32.png" "64:icon_32x32@2x.png" "128:icon_128x128.png" "256:icon_128x128@2x.png" "256:icon_256x256.png" "512:icon_256x256@2x.png" "512:icon_512x512.png" "1024:icon_512x512@2x.png"; do
    px="${spec%%:*}"
    name="${spec##*:}"
    sips -z "$px" "$px" "$BASE_PNG" --out "$ICONSET_DIR/$name" >/dev/null
  done
  iconutil -c icns "$ICONSET_DIR" -o "$RESOURCES_DIR/AppIcon.icns"
fi

cat > "$ZH_LPROJ_DIR/InfoPlist.strings" <<'EOF'
CFBundleDisplayName = "制品工坊";
CFBundleName = "制品工坊";
EOF

cat > "$EN_LPROJ_DIR/InfoPlist.strings" <<'EOF'
CFBundleDisplayName = "Saier Merch";
CFBundleName = "Saier Merch";
EOF

cat > "$CONTENTS_DIR/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>Saier Merch</string>
  <key>CFBundleExecutable</key>
  <string>SaierMerchApp</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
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
  <string>Saier Merch</string>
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
      <string>Saier Merch Project</string>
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
      <string>Saier Merch Project</string>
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
codesign --force --deep --sign - "$APP_DIR"
codesign --verify --deep --strict "$APP_DIR"

echo "==> Bundled $APP_DIR"

if [[ "$DO_ZIP" -eq 1 ]]; then
  ZIP_PATH="$CARGO_TARGET_ROOT/bundle/SaierMerch-macos.zip"
  rm -f "$ZIP_PATH"
  ditto -c -k --keepParent "$APP_DIR" "$ZIP_PATH"
  echo "==> Packaged $ZIP_PATH"
fi

if [[ "$DO_OPEN" -eq 1 ]]; then
  open "$APP_DIR"
fi
