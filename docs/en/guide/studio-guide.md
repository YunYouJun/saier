---
title: Saier Studio Desktop Guide
---

# Saier Studio Desktop Guide

**Saier Studio** is YunLeFun's native desktop painting application (Rust + `wgpu`), engineered for high-FPS tablet drawing, large canvases, offline projects, and AI-native collaboration.

## Desktop Targets

| Target                                    | Distribution                                                        | Architecture                                                                                           |
| ----------------------------------------- | ------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| **macOS Flagship (`Saier.app`)**          | Prebuilt macOS (`arm64`) packages on GitHub Releases (`apps/macos`) | SwiftUI + AppKit native `NSApp.mainMenu`, floating `NSPanel` utility windows & `CAMetalLayer` / `wgpu` |
| **Windows Flagship (`SaierWin.exe`)**     | Self-contained Windows (`x86_64`) packages (`apps/windows`)         | WinUI 3 + Fluent 2 + DX12 `SwapChainPanel`, 240Hz+ independent ink thread & Wintab fallback            |
| **Linux / Source Shell (`saier-studio`)** | Build from source & headless CLI / MCP (`crates/saier-studio`)      | Rust + `SDL3` native tablet pen input + `wgpu` (Metal / Vulkan / DX12) + `egui` workspace              |

See [Download Saier Studio](/en/guide/download) for installers and build commands.

---

## Keymap Presets & Shortcuts

Saier Studio lets you switch between **4 built-in shortcut presets** (`KeymapPreset`) in settings and customize per-command overrides:

- **Saier Default (`SaierDefault`)**
- **SAI2 (`Sai2`)** (includes the classic single-key `D` deselect)
- **Clip Studio Paint (`Csp`)**
- **Photoshop (`Photoshop`)**

### Default Shortcut Quick Reference

| Action                                                        | Shortcut (macOS / Windows)                        |
| ------------------------------------------------------------- | ------------------------------------------------- |
| New / Open / Save Project                                     | `⌘N` / `Ctrl+N`, `⌘O` / `Ctrl+O`, `⌘S` / `Ctrl+S` |
| Undo / Redo                                                   | `⌘Z` / `Ctrl+Z`, `⌘⇧Z` / `Ctrl+Shift+Z`           |
| Pen / Pencil / Marker / Watercolor / Airbrush / Smudge        | `B` / `N` / `M` / `W` / `A` / `S`                 |
| Eraser / Vector Intersection Eraser / Flood Fill / Eyedropper | `E` / `V` / `G` / `I`                             |
| Decrease / Increase Brush Size                                | `[` / `]`                                         |
| Horizontal Canvas Flip / Reset Rotation                       | `H` / `R`                                         |
| Free Transform / Select All / Deselect                        | `⌘T` / `Ctrl+T`, `⌘A` / `Ctrl+A`, `⌘D` / `Ctrl+D` |
| Immersive Pure Canvas / Toggle Left & Right Docks             | `Tab` / `F5` · `F6`                               |

## Sign in to YunLeFun on Native macOS

Press `⌘,` and open **Settings → Account & Sync**. In builds with sign-in enabled, choose **Sign In with YunLeFun** and approve access in the system browser. All windows share one account. From the same panel you can refresh your profile and membership status, switch accounts, or sign out on this Mac. Signing out leaves browser sessions and other devices alone.

Signing in never uploads artwork automatically. When you want to back up or open `.saier` studio projects in the cloud, open **File → Cloud Artworks (.saier)...** (or the Save toolbar menu) and choose between providers: **YunLeFun Cloud (COS)** reuses your app's `saier-macos` OAuth client with incremental storage authorization, sharing your universal YunLeFun membership quota and server single-file limit (strictly read-only `.saier` snapshot export that never commits active on-canvas text or switches tabs; oversized legacy files remain visible and deletable after quota downgrades; downloaded snapshots pass bounded decompression/tile-budget checks and open in a detached tab without overwriting dirty local tabs or recent files, with timelapse excluded by default); active YunLeFun members can also connect external providers such as **Google Drive** (configure `SaierGoogleDriveClientID` and `SaierGoogleDriveRedirectURI` in `Info.plist` for app-scoped `drive.file` PKCE S256 OAuth, Keychain refresh, and streaming `uploadType=resumable` disk uploads; credentials are preserved across cold-start checks or transient outages and cleared on confirmed membership expiry, revocation, or sign-out). If your build lacks the associated domain entitlement, you can still paint, save local projects, export, and look up operations offline as a guest.

## Straighten the Canvas and Find Operations

To straighten the canvas, press the default key `R` while the canvas has focus or click `0°` in the Navigator. In the native macOS app, you can also choose **View → Reset Rotation**. Press `⌘1` in the native app to fit and center the canvas as well.

Open **Help → Operation Assistant** in the native macOS app with the toolbar question mark or the default shortcut `⌘K`. Search by tool, menu title or keyboard shortcut, such as “Eyedropper”, “Tone Curves” or `Cmd+Shift+N`. Use ↑ and ↓ to select a result, Return to run it, and Esc to close the assistant. Deleting, clearing, and merging require confirmation. Leave the search field empty to see up to four available commands recently used on this Mac.

Local search works offline. For more conversational phrasing, use **Configure DeepSeek** to store your API key in Keychain, then click **Ask DeepSeek**. Saier sends the current question and its built-in operation catalog to DeepSeek Flash to find matching entries. Review the steps in the results or use an available action button.

---

## Incremental `.saier` Projects, 60s Autosave, PSD & `.sai2` Read-Only Import

- **Content-Addressed `.saier` Projects**: Pressing `⌘S` / `Ctrl+S` saves incrementally via SQLite WAL + `zstd` compression — only modified `256×256` tiles are compressed and written alongside full history commits and stroke trajectories. Backed by a GPU Tile Atlas and 3-tier LZ4 memory paging (`CpuResident → CompressedLz4 → Evicted`), canvases of `10000×10000`+ with deep layer stacks and undo histories stay within budget.
- **60-Second Background Autosave & Crash Recovery**: Recovery snapshots are written every 60 seconds per document tab into the app data directory and offered safely on relaunch after an unexpected exit.
- **Multi-Layer PSD Import & Export**: Preserves CJK layer names, layer groups (folders), clipping masks, opacity, and common blend modes (`Normal`, `Multiply`, `Screen`, `Overlay`, `AddGlow`) for round-trip work with SAI2, CSP, and Photoshop.
- **Native `.sai2` Read-Only Import**: Drag-and-drop a `.sai2` file or use **File → Import PaintTool SAI 2 (.sai2)...** / Open to import canvas dimensions/DPI, raster layers, layer groups, masks/clipping masks, opacity, lock alpha, watercolor fringe, 21 blend modes, vector pen (`liwk`) lineart (editable via vector anchor tools and the intersection eraser), and `pers` perspective/ellipse/parallel rulers alongside a structured compatibility report (`Sai2ImportReport`) so nothing fails silently. **Note**: `.sai2` is strictly **read-only import** (original `.sai2` files are never overwritten); save continuing work as `.saier` or export to `.psd`.

---

## Color Management & CMYK Soft Proofing

Both the cross-platform desktop shell (`Saier Studio`) and the native macOS shell (`SaierNative.app`) include end-to-end linear color management and non-destructive print proofing:

- **Working Color Profiles**: Under **View → Color Management**, switch between **Convert Working Profile** and **Assign Profile (No Convert)** across `sRGB IEC61966-2.1`, `Display P3`, `Adobe RGB (1998)`, and `ITU-R BT.2020`.
- **ICC v2/v4 I/O & Native Display P3 Rendering**: PNG (`iCCP`), JPEG (`APP2`), and PSD (`0x040F`) import/export automatically read and embed ICC profiles with accurate pixel conversion, while wide-gamut displays render directly in native `Display P3`.
- **Real-Time CMYK Soft Proofing**: Toggle proofing from **View → Color Management** or the status-bar quick switch to preview print output without altering underlying RGB pixels or exported masters:
  - Profiles: `Japan Color 2001 Coated`, `FOGRA39 (ISO Coated v2)`, `US Web Coated (SWOP v2)`, and `Uncoated Newsprint`;
  - Controls: **Gamut Warning** overlay for out-of-gamut colors, **Simulate Paper White**, and **Rendering Intent** (`Relative Colorimetric` / `Perceptual`).

---

## On-Canvas Text Editing, Interactive Rulers & Optical Pigment Mixing

- **On-Canvas Direct Text Editing**: Click any text layer on the canvas to enter inline editing with a blinking cursor, drag/double-click/triple-click selection, live system IME preedit composition, `Left` / `Center` / `Right` alignment, variable font weights, tracking/leading controls, and on-canvas corner resize (`Shift` scales font size proportionally) and rotation handles (`Shift` snaps in 15° steps) with single-step Undo/Redo.
- **Interactive Perspective & Ellipse Ruler Handles**: Drag **VP1 / VP2 / VP3 vanishing points** (`Shift` constrains angles), drag or rotate horizon lines, and adjust ellipse ruler center, major/minor axes, and tilt directly on the canvas with full Undo/Redo support.
- In **Flat Color & Watercolor**, choose **Soft Blend Watercolor** (**SAI2 Soft Blend** on macOS). Press firmly to lay down paint, then ease off over an existing color to soften the transition. **Wet Mixing** opens in **Simple** mode with **Pressure Mix** at 65%. Set it to 0% to disable the response. **Pro** lets you adjust how much light pressure reduces fresh paint and increases pickup and dilution. It also exposes wet edges, pigment mixing, and paper diffusion. Switching modes preserves custom settings until you move the Simple slider.
- Use **Layers → Watercolor Edge** to darken the outline of a layer or group. Release the slider to apply the change in one undo step. Set it to 0% to remove the effect. The original paint stays intact.
- **6-Band Spectral Kubelka-Munk Pigment Mixing, Wet Watercolor Diffusion, Impasto Relief & Color Dynamics / Dual Brush**: Tune **Optical Pigment Mix (KM)**, **Watercolor Physics** (Water Amount, Paper Diffusion, Granulation, Backrun), **Impasto Relief** (Impasto Depth, Paint Gloss), **Color Dynamics** (Hue/Saturation/Lightness/FG-BG jitter & pressure/velocity color shifts), and **Dual Brush** (Secondary Tip, 4 blend modes, scale, scatter, rotation, strength) in the brush inspector — or choose the built-in `pigment_watercolor`, `wet_watercolor`, `pigment_oil`, `impasto_oil`, `palette_knife`, `foliage_dynamics`, and `dual_chalk` presets — for natural yellow + blue → green optical mixing, paper-valley capillary diffusion with coffee-ring water rims, non-destructive 3D normal-mapped paint relief, and deterministic multi-hue foliage or dual-tip masked strokes across both CPU and GPU pipelines (with full `.saierbrush` round-trip). Watercolor diffusion runs on both CPU and GPU Compute pipelines (auto-accelerating large wet regions on GPU), while impasto relief shading renders non-destructively in the live compositor (with an isomorphic WGSL Compute pipeline in `saier-gpu`). Use **Dry Layer** (undoable) to lock wet watercolor strokes and drag-preview document-wide **Impasto Lighting** (azimuth, elevation, relief strength, specular) live; paired with **Tilt / Azimuth** pen dynamics, incremental Mipmap AA, and real-time GPU previews for 11 filters, Liquify, Perspective, and 4×4 Mesh Warp.
- **Opt-In AI Lineart Cleanup & Offline Pure-Rust Lineart Vectorization**: Enable **Settings → AI Assist (Optional, off by default)** to connect **Gemini API (`gemini-nano-banana-3` with native RGBA transparent lineart / `gemini-nano-banana-2.1` / custom Base URL; API keys are stored in the OS Keychain / Credential Manager or env vars and never written to preferences or project files)** or **local Codex CLI (ephemeral read-only sandbox outputting structured vector strokes)**. Cleanup runs asynchronously on a smart selection/draft ROI with context padding, distortion-free aspect framing, and automatic Sobel anti-drift alignment without blocking 240Hz drawing. Results open in an isolated `proposal/*` shadow branch with **120Hz GPU Red/Blue overlay (cyan draft vs. vermilion AI ink), Overlay, and Split curtain** modes, 1px alignment nudging, one-click **Vectorize & Re-ink with Current Brush**, and an optional skippable **animated stroke-by-stroke inking preview**. Any raster lineart layer can also be converted offline via **Layer → Vectorize Raster Layer (Re-ink)** into a native editable `Vector` layer (also exposed as the `raster_vectorize_to_layer` MCP tool).

---

## Pure-Canvas Timelapse & MP4 / MOV Export

Desktop recording (`saier-timelapse`) is **commit-driven** and zero-overhead on the drawing hot path:

1. No screen capture runs during 240Hz pen input; read-only snapshots and `0.25px`-quantized trajectory deltas are recorded only on stroke commit or layer mutations.
2. Viewport zoom, pan, rotation, UI panels, and discarded AI proposals are automatically excluded from the output.
3. Scrub the timeline bar in-app to preview any stroke stage, then export via a 3-tier cascade:
   - **Tier 1 (FFmpeg)**: Uses system `PATH` or an on-demand managed `ffmpeg` in `<app_data_dir>/bin` to export **30s Highlight MP4** or **Stroke Trajectory MP4**.
   - **Tier 2 (macOS / Windows Native Hardware Encoder)**: Falls back to built-in `/usr/bin/avconvert` on macOS or zero-dependency **Windows MediaFoundation (`IMFSinkWriter`)** for `+faststart` H.264 MP4.
   - **Tier 3 (Built-in Pure-Rust Muxer)**: Outputs QuickTime Photo-JPEG `.mov` and `PNG` frame sequences offline with zero external dependencies.
4. **Unified Trajectory JSON (`.saier.trajectory.json`)**: Export or import `saier.trajectory.v1` from the menu bar, recording menu, or via drag-and-drop with two modes: **Load for replay** (safe default, leaves live canvas untouched) and **Import & redraw to canvas** (single undoable commit, resizing blank canvases within GPU limits).

---

## Windows Native Tablet, Transparent Clipboard & Single-Instance Opening

On Windows desktop (`Saier Studio`):

- **Wintab32 + Windows Ink Dual Stack**: Zero-dependency `wintab32.dll` + high-frequency Windows Ink pointer history with live switching in Settings and automatic press-and-hold/ripple feedback suppression.
- **Instant COM File Dialogs**: Open, Save, and Folder dialogs call Win32 COM `IFileOpenDialog` / `IFileSaveDialog` attached modally to the main `HWND` with zero console flash.
- **Full-Alpha PNG & `CF_DIBV5` Clipboard**: Copy/Cut/Paste writes both registered `"PNG"` and `CF_DIBV5` (32-bit BGRA alpha), preserving soft anti-aliased edges cleanly when pasting across browsers, PureRef, QQ/WeChat, Photoshop, and CSP.
- **Single-Instance Tab Routing**: Installing via the NSIS `setup.exe` associates `.saier` / `.saierbrush` / `.psd` / `.sai2`, routing Explorer double-clicks cleanly into new tabs inside the running window.

---

## Auto-Updater & Opt-Out Control

On launch, Saier Studio silently checks `https://dl.yunle.fun/saier/studio-latest.json` (primary CDN with transitional jsDelivr / `raw.githubusercontent.com` mirror fallback) and verifies downloads via pure-Rust SHA-256 hashing before prompting to install.

To disable automatic startup update checks:

- Toggle **Settings → Software Updates** (or click **Disable Auto-Check** on the update banner);
- Or launch with `SAIER_DISABLE_AUTO_UPDATE=1`. Manual **Check for Updates** remains available anytime.
