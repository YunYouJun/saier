#!/usr/bin/env bash
set -euo pipefail

# Build saier-merch-ffi as an Apple XCFramework.
# Options:
#   --release   Build with --release
#   --sim-only  Include macOS + iOS Simulator slices
#   --ios       Include macOS + iOS Device + iOS Simulator slices
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT_DIR="$ROOT/target/apple"
HEADER_SRC="$ROOT/crates/saier-merch-ffi/include/saier_merch_ffi.h"
HEADER_DST="$ROOT/apps/merch-apple/Sources/CSaierMerchFFI/include/saier_merch_ffi.h"
PROFILE="debug"
CARGO_FLAGS=()
INCLUDE_IOS_DEV=0
INCLUDE_IOS_SIM=0

for arg in "$@"; do
  case "$arg" in
    --release)
      PROFILE="release"
      CARGO_FLAGS+=(--release)
      ;;
    --sim-only)
      INCLUDE_IOS_SIM=1
      ;;
    --ios)
      INCLUDE_IOS_SIM=1
      INCLUDE_IOS_DEV=1
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 1
      ;;
  esac
done

cp "$HEADER_SRC" "$HEADER_DST"
mkdir -p "$OUT_DIR/headers"
cp "$HEADER_SRC" "$OUT_DIR/headers/"

# Pick a rustup toolchain that already has the needed iOS targets installed.
CARGO_CMD=(cargo)
pick_ios_toolchain() {
  local need_target="$1"
  if rustup target list --installed | grep -qx "$need_target"; then
    CARGO_CMD=(cargo)
    return 0
  fi
  if rustup toolchain list | grep -q '^stable'; then
    if rustup target list --installed --toolchain stable | grep -qx "$need_target"; then
      echo "==> Using +stable toolchain (has $need_target preinstalled)"
      CARGO_CMD=(cargo +stable)
      return 0
    fi
  fi
  echo "==> Installing $need_target via rustup"
  rustup target add "$need_target"
  CARGO_CMD=(cargo)
}

echo "==> Building saier-merch-ffi for aarch64-apple-darwin ($PROFILE)"
cargo build -p saier-merch-ffi --target aarch64-apple-darwin ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}
XC_ARGS=(-create-xcframework -library "$ROOT/target/aarch64-apple-darwin/$PROFILE/libsaier_merch_ffi.a" -headers "$OUT_DIR/headers")

if [[ "$INCLUDE_IOS_SIM" -eq 1 ]]; then
  pick_ios_toolchain aarch64-apple-ios-sim
  echo "==> Building saier-merch-ffi for aarch64-apple-ios-sim ($PROFILE)"
  "${CARGO_CMD[@]}" build -p saier-merch-ffi --target aarch64-apple-ios-sim ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}
  XC_ARGS+=(-library "$ROOT/target/aarch64-apple-ios-sim/$PROFILE/libsaier_merch_ffi.a" -headers "$OUT_DIR/headers")
fi

if [[ "$INCLUDE_IOS_DEV" -eq 1 ]]; then
  pick_ios_toolchain aarch64-apple-ios
  echo "==> Building saier-merch-ffi for aarch64-apple-ios ($PROFILE)"
  "${CARGO_CMD[@]}" build -p saier-merch-ffi --target aarch64-apple-ios ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}
  XC_ARGS+=(-library "$ROOT/target/aarch64-apple-ios/$PROFILE/libsaier_merch_ffi.a" -headers "$OUT_DIR/headers")
fi

rm -rf "$OUT_DIR/SaierMerchFFI.xcframework"
xcodebuild "${XC_ARGS[@]}" -output "$OUT_DIR/SaierMerchFFI.xcframework"
echo "==> Wrote $OUT_DIR/SaierMerchFFI.xcframework"
