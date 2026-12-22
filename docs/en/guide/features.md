---
title: Features & Highlights
---

# Saier Features & Highlights

**Saier** pairs two purposefully separate engines: the flagship **Native Desktop Studio (`Saier Studio` · Rust + `wgpu`)** for serious illustration sessions, and an independent **Web Engine & SDK (`Saier Web` · TypeScript + PixiJS v8)** for instant browser sketching, cloud rooms, watermark workflows, and web embedding.

## Dual-Track Matrix

| Dimension                   | Web Studio (`site/` + `@saier/*`)                                                                        | Native Desktop `Saier Studio` (`crates/*` + `apps/macos` + `apps/windows`)                                 |
| --------------------------- | -------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| **Positioning**             | Zero-install browser painting, cloud rooms, quick watermark lab                                          | High-FPS low-latency tablet painting, large projects & AI collaboration                                    |
| **Footprint**               | Zero install (browser-instant)                                                                           | macOS `.dmg` ~9.6 MB / Windows self-contained WinUI 3 + DX12 / MCP CLI ~4 MB (zero Electron bloat)         |
| **Core Architecture**       | Pixi-agnostic tiled raster core `@saier/core` + PixiJS v8 display `@saier/pixi`                          | Rust + `wgpu` (WGSL Compute) + native macOS SwiftUI/Metal & Windows WinUI 3/DX12                           |
| **Autosave & Recovery**     | IndexedDB debounced local drafts, `beforeunload` guard & crash recovery                                  | Incremental `.saier` SQLite WAL save, 60s background autosave & crash recovery                             |
| **Timelapse & Replay**      | Unified trajectory recording (`saier.trajectory.v1` / `.saier.trajectory.json`), replay & redraw         | Commit-driven pure-canvas background recording + 30s MP4 / Trajectory MP4 / PNG / `.saier.trajectory.json` |
| **Native MCP & 3D Sync**    | Cloud projects, synced custom brushes (`auth.yunle.fun` + `storage.yunle.fun`), cloud rooms & Pictionary | Built-in `saier-studio mcp-stdio` (23 native tools + MVCC shadow branches) + Blender bridge & 3D mockups   |
| **Print & Merch Templates** | 21 built-in presets, mm↔DPI sizing, crisp SVG guides & transparent checkerboard                          | 21 shared presets, live even-odd trim mask, CMYK soft-proof toggle & export-safe guides                    |

---

## Core Highlights

1. **Lightweight Native Engine (Zero Electron / Zero Bundled FFmpeg)**: Full-LTO pure Rust (`~9.6 MB` macOS `.dmg`, `~4.0–4.1 MB` headless MCP CLI, `~10 KB` Blender bridge) plus self-contained Windows WinUI 3 + DX12. Timelapse export cascades cleanly: FFmpeg → macOS `avconvert` / Windows MediaFoundation H.264 MP4 → built-in QuickTime `.mov`.
2. **AI Native Collaboration (23 MCP Tools + MVCC Shadow Branches)**: Built-in `saier-studio mcp-stdio` connects to Claude Desktop, Cursor, or Codex CLI while keeping `main` lock-free; review `proposal/*` branches with Red/Blue, Overlay, or Split-curtain comparison and single-step `Cmd/Ctrl+Z` undo (see [MCP Guide](/en/guide/mcp-agent)).
3. **Painterly Feel & Dual-Mode Stabilizer**: OS-native pen pressure/tilt (macOS `NSEvent` / Metal, Windows Ink + `wintab32.dll`), **SAI2 dual stabilizer** (`0–15` + `S-1..S-7`), 6-band Kubelka-Munk pigment mixing, wet watercolor diffusion & Dry Layer, non-destructive Impasto relief, Color Dynamics, Dual Brush, and `.saierbrush` / `.myb` / `.abr` import.
4. **Dual-Mode Recording & Pure Timelapse**: Unified `saier.trajectory.v1` (`.saier.trajectory.json`) cross-platform export, replay, and redraw; commit-driven, UI-free background timelapse on Desktop.
5. **Incremental `.saier`, `.sai2` Import & Color-Managed PSD**: Content-addressed `256×256` tiles in SQLite WAL + `zstd`, 60s autosave, read-only `.sai2` import with compatibility report, multi-layer PSD I/O, ICC v2/v4, Display P3, and real-time CMYK soft proofing.
6. **Blender Live Bridge & 3D Foil Mockups (`studio-v0.5.5+`)**: Built-in **`3D Print Mockup & Foil (Blender)`** plugin renders folded flyers, double-sided cards, acrylic stands, **round & heart tinplate badges**, and **doujinshi book covers with spine** (gold/silver/rose gold/holographic foil & spot UV) to `.mp4` / `.png` / `.usdz` / `.blend` via headless Blender, paired with **1-click per-platform latest Blender LTS install** (auto-reuses existing installs; see [Blender Bridge & 3D Mockups](/en/guide/blender-bridge)).
7. **Pro Efficiency & Focus Mode**: Gap-closing flood fill, CSP-style vector intersection eraser, live GPU previews for 11 filters/liquify/mesh warp, inline IME text editing, draggable perspective/ellipse rulers, `Saier` / `SAI2` / `CSP` / `Photoshop` keymap presets, and Focus Mode (`Tab`) with auto-dimming exit peek.
8. **Cloud Sync, Rooms & Quick Watermark Lab**: OAuth 2.1 project/brush sync via `auth.yunle.fun` + `storage.yunle.fun`, invite-link cloud rooms (with Pictionary), and a pixel-exact Web watermark workbench sharing the core engine.
9. **21 Cross-Platform Print & Merch Templates**: Built-in presets for **can badges** (58/75mm round, 65×40 rect, 57×52 heart), **doujinshi books** (B5 color / 600 DPI manga, A5/A4/16K, and **cover spreads with adjustable spine**), **acrylic standees & keychains** (transparent background + slot/punch guides), and **paper goods** (postcards, shikishi, polaroid border, clear cards, laser tickets). Sizing converts `mm ↔ DPI` automatically, with non-destructive bleed/trim/safe/fold overlays, **even-odd trim mask dimming**, and CMYK soft-proof pairing — never baked into PNG/JPEG/PSD exports.

## Further Reading

- [Download Saier Studio](/en/guide/download)
- [Saier Studio Desktop Guide](/en/guide/studio-guide)
- [Blender Bridge & 3D Mockups](/en/guide/blender-bridge)
- [MCP AI Collaboration Guide](/en/guide/mcp-agent)
- [Custom Brushes](/en/guide/custom-brushes) · [Stroke Recording](/en/guide/stroke-recording)
