---
title: Saier Studio Desktop Guide
---

# Saier Studio Desktop Guide

**Saier Studio** is YunLeFun's native desktop painting application (Rust + `wgpu`), engineered for high-FPS tablet drawing, large canvases, offline projects, and AI-native collaboration. See [Download Saier Studio](/en/guide/download) for installers.

## Desktop Targets

| Target                                       | Distribution                                                        | Architecture                                                                                    |
| -------------------------------------------- | ------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| **macOS Flagship (`Saier.app`)**             | Prebuilt macOS (`arm64`) packages on GitHub Releases (`apps/macos`) | SwiftUI + AppKit native menu, floating `NSPanel` utility windows & `CAMetalLayer` / `wgpu`      |
| **Windows Flagship (`SaierWin.exe`)**        | Self-contained Windows (`x86_64`) packages (`apps/windows`)         | WinUI 3 + Fluent 2 + DX12 `SwapChainPanel`, 240Hz+ ink thread & Wintab fallback                 |
| **Linux / Headless Engine (`saier-studio`)** | Headless CLI / MCP / Blender bridge (`crates/saier-studio`)         | Rust headless engine + `wgpu` (Vulkan / GLES); use the Web edition for interactive GUI on Linux |

---

## Keymap Presets & Shortcuts

Switch between **Saier Default**, **SAI2** (includes classic single-key `D` deselect), **Clip Studio Paint**, and **Photoshop** presets in Settings, with per-command overrides.

| Action                                                        | Shortcut (macOS / Windows)                        |
| ------------------------------------------------------------- | ------------------------------------------------- |
| New / Open / Save Project                                     | `⌘N` / `Ctrl+N`, `⌘O` / `Ctrl+O`, `⌘S` / `Ctrl+S` |
| Undo / Redo                                                   | `⌘Z` / `Ctrl+Z`, `⌘⇧Z` / `Ctrl+Shift+Z`           |
| Pen / Pencil / Marker / Watercolor / Airbrush / Smudge        | `B` / `N` / `M` / `W` / `A` / `S`                 |
| Eraser / Vector Intersection Eraser / Flood Fill / Eyedropper | `E` / `V` / `G` / `I`                             |
| Decrease / Increase Brush Size                                | `[` / `]`                                         |
| Horizontal Canvas Flip / Reset Rotation                       | `H` / `R`                                         |
| Free Transform / Select All / Deselect                        | `⌘T` / `Ctrl+T`, `⌘A` / `Ctrl+A`, `⌘D` / `Ctrl+D` |
| Focus Mode (Hide Panels) / Toggle Left & Right Docks          | `Tab` / `F5` · `F6`                               |

- **Focus Mode (`Tab`) exit peek**: Starting in `studio-v0.5.5`, the top exit pill briefly appears and auto-dims while drawing; hover near the top edge to reveal it, or press `Tab` / `Esc` to exit immediately.
- **Straighten & Operation Assistant (macOS)**: Press `R` (or click `0°` in Navigator) to reset rotation and `⌘1` to fit canvas. Press `⌘K` to open **Help → Operation Assistant** for offline search across tools, menus, and shortcuts (optional Keychain-stored DeepSeek API key enables conversational lookup).

---

## Sign In & Cloud Artworks (Native macOS)

Press `⌘,` and open **Settings → Account & Sync** to sign in with YunLeFun via the system browser (shared across all windows; builds without associated domains remain fully usable offline as a guest).

- **Cloud Artworks (`File → Cloud Artworks (.saier)...`)**: Signing in never uploads automatically. Manual uploads export a read-only `.saier` snapshot without touching active tabs or uncommitted text; opening downloads into a detached tab under bounded memory checks.
- **Providers**: Built-in **YunLeFun Cloud (COS)** (reuses membership quota) plus optional **Google Drive** for active members (configure `SaierGoogleDriveClientID` / `SaierGoogleDriveRedirectURI` in `Info.plist`; tokens stay in Keychain).

---

## Migrating Brushes & Habits from SAI2

- **Brushes**: Multi-select import `.abr` (Photoshop) and `.ini` (SAI2, keeping referenced tip/texture images relative). Rename, group, sort, or enable compact SAI2 view.
- **Stabilizer & temp tools**: `0..15` weighted smoothing and `S-1..S-7` pull-string; hold `E` for temporary erase or `I` for eyedropper and release to return. Drag flood fill across closed regions for single-undo batch fill.
- **Watercolor fringe & paper**: Tune `1–15 px` watercolor edges and paper texture scale/strength per layer (imported automatically from `.sai2`).

---

## Incremental `.saier`, 60s Autosave, PSD & `.sai2` Import

- **`.saier` projects**: Content-addressed `256×256` tiles in SQLite WAL + `zstd` with full history and trajectories; backed by GPU Tile Atlas and 3-tier LZ4 memory paging for `10000×10000+` canvases.
- **60s background autosave**: Writes dirty tabs to an isolated recovery DB every 60s for safe per-tab recovery after crashes (still press `⌘S` / `Ctrl+S` at milestones).
- **PSD delivery**: Preserves CJK names, group blend modes, clipping masks, alpha lock, and ZIP-compressed masks.
- **`.sai2` read-only import**: Drag-and-drop or use **File → Import PaintTool SAI 2 (.sai2)...** for layers, groups, masks, watercolor edge, 21 blend modes, vector pen (`liwk`) lineart, and `pers` rulers alongside `Sai2ImportReport`. **Original `.sai2` files are never overwritten**; save continuing work as `.saier` or `.psd`.

---

## Color Management & CMYK Soft Proofing

Under **View → Color Management**:

- **Working profiles**: Convert or assign `sRGB`, `Display P3`, `Adobe RGB (1998)`, or `ITU-R BT.2020`. PNG / JPEG / PSD I/O reads and embeds ICC v2/v4 profiles, with native `Display P3` rendering on wide-gamut displays.
- **CMYK soft proofing**: Non-destructively preview `Japan Color 2001 Coated`, `FOGRA39`, `SWOP v2`, and `Uncoated Newsprint` with **Gamut Warning**, **Simulate Paper White**, and `Relative Colorimetric` / `Perceptual` intents.
- **Print & merch template studio**: Press **`⌘⇧N`** on macOS, or open **File → New Print & Merch Canvas…** / **Welcome Hub → Print Templates…** to pick from 21 built-in presets (badges, doujinshi pages & adjustable-spine cover spreads, acrylic standees/keychains, postcards, shikishi, polaroids, clear cards, tickets). Toggle guides, trim mask dimming, or clear the template under **View → Print Template Guides** — exports never bake guides into pixels.

---

## Inline Text, Interactive Rulers, Optical Media & Opt-In AI Cleanup

- **On-canvas text**: Click any text layer for inline editing with IME preedit, variable weights, tracking/leading, and resize/rotate handles (`Shift` constrains ratio / 15° snap).
- **Interactive rulers**: Drag VP1/VP2/VP3 vanishing points, horizons, and ellipse axes directly on the canvas with Undo/Redo.
- **Pigment mixing, watercolor & impasto**:
  - **Soft Blend Watercolor**: Opens in **Simple** mode (Pressure Mix 65%); **Pro** exposes wet edge, pigment mixing, diffusion, and backrun with undoable **Dry Layer**.
  - **6-band Kubelka-Munk & Impasto**: Built-in presets (`pigment_watercolor`, `wet_watercolor`, `pigment_oil`, `impasto_oil`, `palette_knife`, `foliage_dynamics`, `dual_chalk`), live global impasto lighting, Color Dynamics, Dual Brush, and Tilt/Azimuth dynamics.
- **Opt-in AI lineart cleanup & offline vectorization** (off by default):
  - Configure **Gemini API** (Keychain/CredMan keys) or **local Codex CLI** in **Settings → AI Assist**.
  - Results land in an isolated `proposal/*` shadow branch with **120Hz GPU Red/Blue, Overlay, and Split curtain** review, 1px nudging, anti-drift alignment, and one-click vectorization. Any raster layer can also be vectorized offline via **Layer → Vectorize Raster Layer (Re-ink)** (`raster_vectorize_to_layer` MCP tool).

---

## 3D Foil Mockups & Pure-Canvas Timelapse

- **3D Print Mockup & Foil Preview (`studio-v0.5.5+`)**: Open **`3D Print Mockup & Foil (Blender)`** under **Filters → Extensions & Lineart Actions** or **Settings → Plugins** to create front/back/foil/UV layers and render `.mp4`, `.png`, `.usdz`, or `.blend` via local Blender — including **1-click per-platform latest Blender LTS install** (see [Blender Bridge & 3D Mockups](/en/guide/blender-bridge)).
- **Pure-canvas timelapse (`saier-timelapse`)**: Commit-driven, zero screen-capture overhead, excluding UI, zoom/pan, and discarded AI proposals. Export cascades cleanly:
  1. **FFmpeg** (system `PATH` or on-demand `<app_data_dir>/bin`) → 30s Highlight MP4 / Stroke Trajectory MP4;
  2. **OS hardware encoder** (macOS `avconvert` / Windows MediaFoundation) → `+faststart` H.264 MP4;
  3. **Built-in pure-Rust muxer** → QuickTime `.mov` and `PNG` sequences.
- **Unified Trajectory JSON (`.saier.trajectory.json`)**: Export or import with two modes: replay only (safe default) or atomic undoable redraw onto canvas.

---

## Windows Native Features & Auto-Updater

- **Windows native**: `Wintab32` + Windows Ink dual stack (press-and-hold/ripple suppressed), modal Win32 COM file dialogs, full-alpha `PNG` + `CF_DIBV5` clipboard, and single-instance tab opening for `.saier` / `.saierbrush` / `.psd` / `.sai2` via the NSIS installer.
- **Auto-updater**: Silently checks `https://dl.yunle.fun/saier/studio-latest.json` with SHA-256 verification. Disable anytime in **Settings → Software Updates** or with `SAIER_DISABLE_AUTO_UPDATE=1`.
