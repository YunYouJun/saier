---
title: Saier Studio Desktop Guide
---

# Saier Studio Desktop Guide

**Saier Studio** is YunLeFun's native desktop painting application (Rust + `wgpu`), engineered for high-FPS tablet drawing, large canvases, offline projects, and AI-native collaboration.

## Two Desktop Targets

| Target                                                        | Distribution                                                              | Architecture                                                                                           |
| ------------------------------------------------------------- | ------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| **Cross-Platform Desktop (`Saier.app` / `saier-studio.exe`)** | Prebuilt macOS (`arm64`) & Windows (`x86_64`) packages on GitHub Releases | Rust + `SDL3` native tablet pen input + `wgpu` (Metal / Vulkan / DX12) + `egui` workspace              |
| **Native macOS Shell (`SaierNative.app`)**                    | Build / bundle from source (`apps/macos` + `saier-studio-ffi`)            | SwiftUI + AppKit native `NSApp.mainMenu`, floating `NSPanel` utility windows & `CAMetalLayer` / `wgpu` |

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

---

## Incremental `.saier` Projects, 60s Autosave & PSD I/O

- **Content-Addressed `.saier` Projects**: Pressing `⌘S` / `Ctrl+S` saves incrementally via SQLite WAL + `zstd` compression — only modified `256×256` tiles are compressed and written alongside full history commits and stroke trajectories.
- **60-Second Background Autosave & Crash Recovery**: Recovery snapshots are written every 60 seconds per document tab into the app data directory and offered safely on relaunch after an unexpected exit.
- **Multi-Layer PSD Import & Export**: Preserves CJK layer names, layer groups (folders), clipping masks, opacity, and common blend modes (`Normal`, `Multiply`, `Screen`, `Overlay`, `AddGlow`) for round-trip work with SAI2, CSP, and Photoshop.

---

## Pure-Canvas Timelapse & MP4 / MOV Export

Desktop recording (`saier-timelapse`) is **commit-driven** and zero-overhead on the drawing hot path:

1. No screen capture runs during 240Hz pen input; read-only snapshots and `0.25px`-quantized trajectory deltas are recorded only on stroke commit or layer mutations.
2. Viewport zoom, pan, rotation, UI panels, and discarded AI proposals are automatically excluded from the output.
3. Scrub the timeline bar in-app to preview any stroke stage, then export via a 3-tier cascade:
   - **Tier 1 (FFmpeg)**: Uses system `PATH` or an on-demand managed `ffmpeg` in `<app_data_dir>/bin` to export **30s Highlight MP4** or **Stroke Trajectory MP4**.
   - **Tier 2 (macOS / Windows Native Hardware Encoder)**: Falls back to built-in `/usr/bin/avconvert` on macOS or zero-dependency **Windows MediaFoundation (`IMFSinkWriter`)** for `+faststart` H.264 MP4.
   - **Tier 3 (Built-in Pure-Rust Muxer)**: Outputs QuickTime Photo-JPEG `.mov` and `PNG` frame sequences offline with zero external dependencies.

---

## Windows Native Tablet, Transparent Clipboard & Single-Instance Opening

On Windows desktop (`Saier Studio`):

- **Wintab32 + Windows Ink Dual Stack**: Zero-dependency `wintab32.dll` + high-frequency Windows Ink pointer history with live switching in Settings and automatic press-and-hold/ripple feedback suppression.
- **Instant COM File Dialogs**: Open, Save, and Folder dialogs call Win32 COM `IFileOpenDialog` / `IFileSaveDialog` attached modally to the main `HWND` with zero console flash.
- **Full-Alpha PNG & `CF_DIBV5` Clipboard**: Copy/Cut/Paste writes both registered `"PNG"` and `CF_DIBV5` (32-bit BGRA alpha), preserving soft anti-aliased edges cleanly when pasting across browsers, PureRef, QQ/WeChat, Photoshop, and CSP.
- **Single-Instance Tab Routing**: Installing via the NSIS `setup.exe` associates `.saier` / `.saierbrush` / `.psd`, routing Explorer double-clicks cleanly into new tabs inside the running window.

---

## Auto-Updater & Opt-Out Control

On launch, Saier Studio silently checks `https://dl.yunle.fun/saier/studio-latest.json` (primary CDN with transitional jsDelivr / `raw.githubusercontent.com` mirror fallback) and verifies downloads via pure-Rust SHA-256 hashing before prompting to install.

To disable automatic startup update checks:

- Toggle **Settings → Software Updates** (or click **Disable Auto-Check** on the update banner);
- Or launch with `SAIER_DISABLE_AUTO_UPDATE=1`. Manual **Check for Updates** remains available anytime.
