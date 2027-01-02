---
title: Download Saier Studio
---

# Download Saier Studio

**Saier Studio** is the desktop edition of Saier, with a Rust painting engine and native macOS and Windows apps. The [Saier Web Edition](https://saier.yunle.fun) runs directly in the browser.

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

::: info YunMerch (云打样) Standalone Merch Client
For print-ready merch templates and 3D mockups, **YunMerch (云打样)** has its dedicated product & download page at <https://www.yunle.fun/apps/yunmerch> (online trial: <https://saier.yunle.fun/merch/>).
:::

## Artifacts & Companion Packages

Choose the file for your system from the assets for the intended `studio-v*` release. macOS ships exclusively the flagship native `Saier.app` edition (Apple Silicon, macOS 15 or later).

| Platform / component             | Artifact                                                                    | Notes                                                                                                                                                                                                                                                         |
| -------------------------------- | --------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **macOS native (Apple Silicon)** | `Saier-Native-macos-arm64.dmg` / `.zip`                                     | macOS 15 or later. SwiftUI, AppKit, and Metal. Local source builds are named `SaierNative.app`.                                                                                                                                                               |
| **Windows (`x86_64`)**           | `Saier-Studio-windows-x86_64-setup.exe` / `Saier-Studio-windows-x86_64.zip` | Self-contained native WinUI 3 + DX12 (`SaierWin.exe` + `saier_studio_ffi.dll`). The NSIS installer registers `.saier`, `.saierbrush`, `.psd`, and `.sai2` file associations. Extract the entire portable archive to one folder before running `SaierWin.exe`. |
| **Linux headless CLI / MCP**     | `saier-studio-cli-linux-x86_64.tar.gz`                                      | Command-line engine with 23 native MCP tools available through `saier-studio mcp-stdio`.                                                                                                                                                                      |
| **Windows headless CLI / MCP**   | `saier-studio-cli-windows-x86_64.zip`                                       | Windows command-line engine and headless MCP server.                                                                                                                                                                                                          |
| **Blender Bridge & 3D Mockups**  | `saier-studio-blender-bridge.zip`                                           | ~10 KB pure-Python extension (live camera/pass sync & 3D foil print mockups). Studio also includes 1-click per-platform latest Blender LTS installation.                                                                                                      |

The desktop builds use the Rust painting engine and ship without Electron or a bundled static FFmpeg binary. See the download portal and release manifest for exact sizes and checksums.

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

## Installation and First Launch

- **macOS**: Open the `.dmg` for your chosen edition, drag `Saier.app` to Applications, and double-click the app. For a signed and notarized release, follow the system prompts. For an unnotarized beta shared by the maintainer, verify its source and SHA-256 first. After trying to open it, use **System Settings → Privacy & Security → Open Anyway** to add an exception for that app. If macOS reports that the package is damaged or contains malware, obtain a fresh copy from a trusted source. [Apple’s first-launch instructions](https://support.apple.com/en-us/102445)
- **Windows** — Windows 0.4.0 has no embedded Authenticode signature. Verify the [signed download record](https://github.com/YunYouJun/saier/attestations/80811321) using the [Code signing policy](https://github.com/YunYouJun/saier/blob/main/CODE_SIGNING.md). Extract the entire portable archive to one folder before launching. Stop if verification fails.

## Build & Run from Source

```bash
# 1. On Windows, launch native WinUI 3 or build self-contained portable .zip + NSIS setup.exe:
pnpm studio:win:desktop
pnpm studio:win:bundle

# 2. Run native macOS SwiftUI + Metal shell (apps/macos + saier-studio-ffi)
pnpm studio:macos:native

# 3. Bundle native macOS SwiftUI + Metal app (SaierNative.app) locally
pnpm studio:macos:bundle        # alias: pnpm studio:macos:native:bundle

# 4. Run headless MCP stdio server (Linux / macOS / Windows)
pnpm studio:mcp
```

See [Cross-Platform Release Engineering](/design/release-engineering) and [Native Engine Architecture](/design/native-engine) for packaging and auto-update details.
