---
title: Download Saier Studio
---

# Download Saier Studio

**Saier Studio** is the flagship pure-Rust (`wgpu`) native desktop painting application (~9 MB), distinct from the [Saier Web Edition](https://saier.yunle.fun) (TypeScript + PixiJS v8).

## Official Download Channels

| Channel                   | URL                                             | Notes                                                                                                                    |
| ------------------------- | ----------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------ |
| **Web Download Portal**   | <https://saier.yunle.fun/download>              | Auto-detects your OS and shows live version sizes & SHA-256 checksums                                                    |
| **YunLeFun App Homepage** | <https://www.yunle.fun/apps/saier>              | Product overview, highlights, and recommended download links                                                             |
| **Release Manifest JSON** | `https://dl.yunle.fun/saier/studio-latest.json` | Primary `app-release-manifest.v1` metadata on Cloudflare R2 CDN (with per-tag `SHA256SUMS.txt` & GitHub mirror fallback) |
| **GitHub Releases**       | <https://github.com/YunYouJun/saier/releases>   | All `studio-v*` releases, release notes, and full fallback artifact archive                                              |

::: tip Note on Release Tags
This repository publishes both npm packages (`v*` tags) and native desktop releases (`studio-v*` tags). Always download desktop binaries from the Web Download Portal, Release Manifest, or `studio-v*` release tags rather than `/releases/latest` (which switches to npm tags whenever an npm package is published).
:::

## Artifacts & Companion Packages

| Platform / Component              | Artifact                                                                     | Approx. Size      | Notes                                                                                                                                                                                                                                       |
| --------------------------------- | ---------------------------------------------------------------------------- | ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **macOS (Apple Silicon `arm64`)** | `Saier-Studio-macos-arm64.dmg`<br>`Saier-Studio-macos-arm64.zip`             | ~9.6 MB / ~9.4 MB | Prebuilt self-contained `Saier.app` (Rust + `wgpu` Metal + `egui` + bundled `libSDL3.0.dylib`, no Homebrew needed); `.dmg` recommended. The native SwiftUI + Metal shell (`apps/macos` → `SaierNative.app`) can be built from source below. |
| **Windows (`x86_64`)**            | `Saier-Studio-windows-x86_64-setup.exe`<br>`Saier-Studio-windows-x86_64.zip` | ~4.5 MB / ~8.7 MB | `setup.exe` is an NSIS installer with `.saier` / `.saierbrush` / `.psd` / `.sai2` file associations; `.zip` is a portable archive (keep `saier-studio.exe` and `SDL3.dll` in the same folder)                                               |
| **Linux Headless CLI / MCP**      | `saier-studio-cli-linux-x86_64.tar.gz`                                       | ~4.1 MB           | Headless binary providing `saier-studio mcp-stdio` with 21 native MCP tools                                                                                                                                                                 |
| **Windows Headless CLI / MCP**    | `saier-studio-cli-windows-x86_64.zip`                                        | ~4.0 MB           | Windows CLI and headless MCP stdio server                                                                                                                                                                                                   |
| **Blender 5.2 LTS Bridge**        | `saier-studio-blender-bridge.zip`                                            | ~10 KB            | Pure Python stdlib Blender 4.5 / 5.2+ extension for live camera perspective & render pass sync                                                                                                                                              |

::: info Why is the native installer only ~9 MB?
Saier Studio compiles via full-LTO pure Rust (`wgpu` + `SDL3` + `egui`) with zero Electron/Chromium runtime bloat and no bundled static FFmpeg binary (timelapse export uses a **local FFmpeg → macOS `avconvert` / Windows MediaFoundation hardware H.264 MP4 → built-in QuickTime `.mov`** 3-tier cascade). You get native tablet latency, hardware H.264 MP4 export without FFmpeg, and 16-bit GPU tile compute in an instant-start ~9 MB download.
:::

## Verify Checksums (SHA-256)

Every release publishes `SHA256SUMS.txt`:

```bash
# macOS / Linux
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
```

```powershell
# Windows PowerShell
Get-FileHash .\Saier-Studio-windows-x86_64.zip -Algorithm SHA256
```

## First-Launch Notes (Unsigned MVP Build)

Until commercial Apple Developer ID and Windows Authenticode signing are enabled:

- **macOS Gatekeeper**:
  1. Drag `Saier.app` into `/Applications`;
  2. Right-click `Saier.app` → **Open** (or **System Settings → Privacy & Security → Open Anyway**);
  3. Or run in Terminal: `xattr -cr /Applications/Saier.app`.
- **Windows SmartScreen**:
  1. Run `Saier-Studio-windows-x86_64-setup.exe`, or extract the entire `Saier-Studio-windows-x86_64.zip` archive into a folder (do **not** launch directly from the ZIP preview; keep `saier-studio.exe` and `SDL3.dll` side by side);
  2. If SmartScreen prompts, click **More info → Run anyway**.

## Build & Run from Source

```bash
# 1. Run cross-platform desktop studio (Rust + SDL3 + wgpu + egui)
pnpm studio:desktop
# On Windows, launch or build portable .zip + NSIS setup.exe:
pnpm studio:win:desktop
pnpm studio:win:bundle

# 2. Run native macOS SwiftUI + Metal shell (apps/macos + saier-studio-ffi)
pnpm studio:macos:native

# 3. Bundle macOS .app / .dmg locally
pnpm studio:macos:bundle        # SDL3 + egui Saier.app
pnpm studio:macos:native:bundle # SwiftUI + Metal SaierNative.app

# 4. Run headless MCP stdio server
pnpm studio:mcp
```

See [Cross-Platform Release Engineering](/design/release-engineering) and [Native Engine Architecture](/design/native-engine) for packaging and auto-update details.
