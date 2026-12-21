---
title: Features & Highlights
---

# Saier Features & Highlights

**Saier** pairs two purposefully separate engines: the flagship **Native Desktop Studio (`Saier Studio` · Rust + `wgpu`)** for serious illustration sessions, and an independent **Web Engine & SDK (`Saier Web` · TypeScript + PixiJS v8)** for instant browser sketching, cloud rooms, watermark workflows, and web embedding.

## Dual-Track Matrix

| Dimension                | Web Studio (`site/` + `@saier/*`)                                                                        | Native Desktop `Saier Studio` (`crates/*` + `apps/macos` + `apps/windows`)                                 |
| ------------------------ | -------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| **Positioning**          | Zero-install browser painting, cloud rooms, quick watermark lab                                          | High-FPS low-latency tablet painting, large projects & AI collaboration                                    |
| **Footprint**            | Zero install (browser-instant)                                                                           | macOS `.dmg` ~9.6 MB / Windows self-contained WinUI 3 + DX12 / MCP CLI ~4 MB (zero Electron bloat)         |
| **Core Architecture**    | Pixi-agnostic tiled raster core `@saier/core` + PixiJS v8 display `@saier/pixi`                          | Rust + `wgpu` (WGSL Compute) + native macOS SwiftUI/Metal & Windows WinUI 3/DX12                           |
| **Autosave & Recovery**  | IndexedDB debounced local drafts, `beforeunload` guard & crash recovery                                  | Incremental `.saier` SQLite WAL save, 60s background autosave & crash recovery                             |
| **Timelapse & Replay**   | Unified trajectory recording (`saier.trajectory.v1` / `.saier.trajectory.json`), replay & redraw         | Commit-driven pure-canvas background recording + 30s MP4 / Trajectory MP4 / PNG / `.saier.trajectory.json` |
| **Native MCP & 3D Sync** | Cloud projects, synced custom brushes (`auth.yunle.fun` + `storage.yunle.fun`), cloud rooms & Pictionary | Built-in `saier-studio mcp-stdio` (23 native tools + MVCC shadow branches) + Blender 5.2 LTS live sync     |

---

## Core Highlights

1. **Lightweight Native Engine (Zero Electron / Zero Bundled FFmpeg)**: Built with full-LTO pure Rust (`~9.6 MB` macOS `Saier-Native-macos-arm64.dmg` SwiftUI + AppKit + Metal, self-contained Windows WinUI 3 + DX12 `SaierWin.exe` + `saier_studio_ffi.dll`, `~4.0–4.1 MB` headless MCP CLI, `~10 KB` Blender bridge). No Electron/Chromium runtime and no static FFmpeg bundle (uses local FFmpeg → macOS `avconvert` / Windows MediaFoundation native H.264 MP4 → built-in QuickTime `.mov`), delivering instant cold start.
2. **AI Native Collaboration (23 Built-in MCP Tools + MVCC Shadow Branches)**: Built-in headless `saier-studio mcp-stdio` connects directly to Claude Desktop, Cursor, or Codex CLI with zero third-party plugins while keeping human painting on `main` lock-free; review AI `proposal/*` branches with split-curtain comparison and single-step `Cmd/Ctrl+Z` undo (see the [MCP Collaboration Guide](/en/guide/mcp-agent)).
3. **Painterly Feel & Dual-Mode Stabilizer**: OS-native pen pressure/tilt capture (macOS `NSEvent` / Metal, Windows Ink + `wintab32.dll` dual stack), **SAI2 dual stabilizer** (`0–15` weighted smoothing + `S-1..S-7` pull-string), centripetal Catmull-Rom curve smoothing, wet watercolor mixing, smudge, paper grains, and `.saierbrush` / `.myb` / `.abr` import.
4. **Dual-Mode Recording & Pure Timelapse**: Unified `saier.trajectory.v1` (`.saier.trajectory.json`) cross-platform export, replay, and redraw across Web, Desktop, and MCP; commit-driven, UI-free background timelapse on Desktop with 3-tier export (FFmpeg → macOS `avconvert` / Windows MediaFoundation H.264 MP4 → pure-Rust QuickTime `.mov`).
5. **Incremental `.saier` & Multi-Layer PSD**: Content-addressed `256×256` tile storage in SQLite WAL + `zstd`, 60s autosave, and full PSD group/mask/blend-mode interoperability.
6. **OAuth 2.1 Cloud Sync & Rooms**: Unified sign-in via `auth.yunle.fun`, project/brush sync on `storage.yunle.fun`, and invite-link collaborative cloud rooms with `viewer` / `driver` / `multi-editor` permissions.
7. **Pro Efficiency & Blender 5.2 Live Bridge**: Reference-layer gap-closing flood fill, CSP-style vector intersection eraser, liquify, 4×4 mesh warp, tone curves, cel animation onion skin, `Saier` / `SAI2` / `CSP` / `Photoshop` keymap presets, and live Blender viewport/perspective sync.
8. **Quick Watermark Workbench**: Drop/paste an image in the Web app to create a pixel-exact canvas with text/image watermarks, grid snapping, and seamless transition into the full painting workspace.

## Further Reading

- [Download Saier Studio](/en/guide/download)
- [Saier Studio Desktop Guide](/en/guide/studio-guide)
- [MCP AI Collaboration Guide](/en/guide/mcp-agent)
- [Blender 5.2 Live Bridge Guide](/en/guide/blender-bridge)
- [Custom Brushes](/en/guide/custom-brushes)
- [Stroke Recording](/en/guide/stroke-recording)
