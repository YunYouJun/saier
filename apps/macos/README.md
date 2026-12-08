# SaierMac (Native macOS SwiftUI + Metal Shell)

Native macOS desktop shell for **云绘 Saier Studio**, built with SwiftUI, AppKit (`NSApp.mainMenu` + floating `NSPanel` utility windows), and `CAMetalLayer` / `wgpu` via the C-ABI bridge in [`crates/saier-studio-ffi`](../../crates/saier-studio-ffi).

## Prerequisites

- macOS 15+
- Xcode / Swift 6 toolchain (`swift --version`)
- Rust toolchain (`cargo`)

## Commands (from repository root)

```bash
# Build saier-studio-ffi (debug) and run the native macOS SwiftUI app
pnpm studio:macos:native

# Bundle target/bundle/SaierNative.app
pnpm studio:macos:native:bundle

# Bundle and launch SaierNative.app
pnpm studio:macos:native:app

# Build release .zip and .dmg packages
pnpm studio:macos:native:release
```

## Running Swift Tests

```bash
cargo build -p saier-studio-ffi
SAIER_FFI_LIB_DIR="$(pwd)/target/debug" swift test --package-path apps/macos
```
