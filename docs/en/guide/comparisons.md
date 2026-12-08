---
title: Comparisons (SAI / Procreate / Krita)
---

# Saier vs. SAI / Procreate / Krita

**云绘 (Saier)** does not set out to clone any single painting app. Instead, it combines the **snappy stabilizer feel of SAI**, the **intuitive, UI-free timelapse focus of Procreate**, and the **open-source ethos of Krita**, while pushing four distinct architectural advantages:

1. **True Cross-Platform Reach (Web + macOS + Windows + Linux CLI)** — instant zero-install browser painting paired with an offline native desktop client;
2. **~9 MB Ultra-Light Footprint & Rust + `wgpu` Performance** — built without Electron/Chromium or bundled static FFmpeg bloat;
3. **Deep macOS Native UI Adaptation** — alongside the prebuilt Metal `Saier.app`, `apps/macos` provides a native **SwiftUI + AppKit (`NSApp.mainMenu`, floating `NSPanel`) + `CAMetalLayer`** shell;
4. **Native 21-Tool MCP AI Collaboration + `0.25px` Trajectory Recording** — out-of-the-box AI shadow branching plus ultra-compact pure-canvas video export.

---

## Side-by-Side Matrix

| Dimension                               | Saier (`Web + Saier Studio`)                                                                                                                                                                         | Easy Paint Tool SAI / SAI2                                   | Procreate                                            | Krita                                                                                                           |
| --------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------ | ---------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| **Platform Reach**                      | **Web (any modern browser) + macOS (`arm64`) + Windows (`x64`) + Linux Headless CLI**                                                                                                                | Windows only (Wine/VM needed on macOS)                       | iPadOS only (no macOS / Windows / Web desktop build) | Windows / macOS / Linux / Android (no zero-install Web app)                                                     |
| **Footprint & Cold Start**              | **~9.6 MB macOS `.dmg` / ~8.7 MB Windows `.zip` / ~4 MB MCP CLI** (zero Electron or bundled FFmpeg, instant cold start)                                                                              | A few MB, famously fast startup                              | Hundreds of MB via iPadOS App Store                  | Hundreds of MB across Qt + C++ runtimes, heavier cold start                                                     |
| **macOS Native UI Polish**              | **Two native paths**: prebuilt self-contained `wgpu` Metal `Saier.app`, plus source-buildable native **SwiftUI + AppKit (`NSApp.mainMenu` / floating `NSPanel`) + `CAMetalLayer`** `SaierNative.app` | No native macOS build                                        | No macOS build                                       | Cross-platform Qt widget toolkit rather than native AppKit/SwiftUI                                              |
| **Engine & Brush Feel**                 | Rust + `wgpu` (16-bit linear sparse tiles) + Web PixiJS v8; **SAI2 dual-mode stabilizer (`S-1..S-7` tether)**, wet watercolor mixing, paper grain & 4 keymap presets                                 | Lightweight CPU ink/blend engine with iconic stabilizer feel | Smooth Metal touch engine with tactile brush library | Deep C++ brush engines, CMYK, HDR & mature VFX/print pipeline                                                   |
| **Trajectory Recording & Video Export** | **Commit-driven UI-free recording + `0.25px` delta trajectory (`zstd`)**; 3-tier compact export (FFmpeg → macOS `avconvert` → built-in Rust `.mov`); Web `stroke-log.v1` replay                      | No built-in timelapse or trajectory recorder                 | Built-in UI-free timelapse (30s / full)              | Built-in Recorder Docker (captures frame sequence; video muxing typically requires configuring external FFmpeg) |
| **Native AI Collaboration & 3D Bridge** | **Built-in headless `saier-studio mcp-stdio` (21 native tools)** + MVCC `proposal/*` shadow branches + single-step `Cmd/Ctrl+Z` undo + **~10 KB Blender 5.2 Bridge**                                 | No native AI protocol or 3D camera bridge                    | No native MCP or external agent protocol             | Relies on third-party Python plugins calling external generators without engine-level MVCC branching            |
| **License & Embeddable SDK**            | **Open source (MPL-2.0)** with embeddable `saier` / `@saier/*` npm SDK for Web/Vue/React                                                                                                             | Proprietary commercial license                               | Proprietary commercial App (iPadOS)                  | Open source (GPL-3.0 desktop app; no browser JS/TS runtime SDK)                                                 |

---

## Detailed Comparisons

### 1. vs. SAI / SAI2: Preserving the Snap, Removing Platform Limits

**SAI / SAI2** won generations of illustrators with tiny memory footprints, instant launch times, and rock-solid `S-1..S-7` pull-string stabilization.

- **What Saier keeps**: Instant cold start (`~8.7 MB` Windows `.zip`), **SAI2 dual-mode stabilization (`0–15` weighted smoothing + `S-1..S-7` pull-string)**, an opt-in **SAI2 keymap preset** (including classic `D` to deselect), and Luminance-to-Transparency lineart workflows.
- **What Saier adds**:
  1. **Native macOS & Browser Support**: First-class Apple Silicon Metal execution and zero-install Web canvas without Wine wrappers or VMs;
  2. **Built-in Trajectory & Pure Video Export**: Export compact 30s or stroke-by-stroke timelapse videos directly with zero screen-capture software;
  3. **Modern Persistence & AI Workflow**: Incremental 60s SQLite `.saier` autosave, `.myb` / `.abr` / `.saierbrush` import, multi-layer PSD round-tripping, and 21-tool native MCP support.

### 2. vs. Procreate: Pure-Canvas Timelapse Everywhere

**Procreate** proved how liberating clean, UI-free timelapse playback and focused canvases can feel—but remains locked to iPad hardware.

- **Shared philosophy**:
  1. **Commit-driven UI-free background timelapse** keeps 240Hz drawing completely unblocked, stripping out canvas zoom/pan jitter, panels, and discarded AI drafts;
  2. Clean canvas-first ergonomics (`Tab` pure canvas toggle, `H` horizontal flip check, floating reference window, cel animation onion skin).
- **Where Saier goes further**:
  1. **Desktop Tablets + Browsers + Open Files**: Paint on macOS, Windows tablets, or any browser with content-addressed `.saier` databases and layered PSD export;
  2. **Sub-10 MB Native Binary + Native MCP**: Standard JSON-RPC MCP tool calls let coding/creative agents assist on isolated shadow branches that you inspect via split curtain before merging.

### 3. vs. Krita: Lightweight Speed, Native macOS UI & Engine-Level MCP

**Krita** is an extraordinary open-source powerhouse—if you need **battle-tested CMYK print workflows, rich color-management filters, Python scripting, and decades of plug-in maturity**, Krita remains ahead in breadth. Saier optimizes deliberately for the opposite axis:

- **Order-of-Magnitude Smaller Footprint**: Krita ships hundreds of megabytes of C++/Qt dependencies. `Saier Studio` compiles pure Rust + `wgpu` + minimal `SDL3` without bundling static FFmpeg, keeping macOS `.dmg` at **~9.6 MB**, Windows `.zip` at **~8.7 MB**, and headless CLI/MCP binaries around **~4 MB**.
- **Native macOS Desktop Shell (`apps/macos`)**: Cross-platform toolkits often feel foreign on macOS. Saier's [`apps/macos`](https://github.com/YunYouJun/saier/blob/main/apps/macos/README.md) (`SaierNative.app`, source-buildable via `pnpm studio:macos:native`) pairs **SwiftUI + AppKit (`NSApp.mainMenu`, floating `NSPanel` palettes) + Metal `CAMetalLayer`** directly over the Rust `wgpu` engine for crisp native macOS behavior.
- **Embeddable Web Runtime**: Unlike desktop-only suites, `@saier/core` + `@saier/pixi` power a zero-install Web studio and reusable npm packages.
- **MVCC AI Shadow Branches**: Instead of bolting AI onto plugins that overwrite active layers or require manual masking, Saier builds MVCC `proposal/*` isolation directly into its command and tile engine.

---

::: tip Choosing the Right Tool

- Choose **Krita** (or CSP / Photoshop) when you need **mature CMYK print production, deep color-filter stacks, and established studio plugin ecosystems**.
- Choose **Procreate** when your primary workflow is **portable Apple Pencil sketching on iPad**.
- Choose **Saier** when you want an **open-source, sub-10 MB pure-Rust + `wgpu` painting studio (plus zero-install Web canvas)** with SAI2-style stabilization, compact trajectory/MP4 export, native macOS UI integration, and built-in MCP AI collaboration:
  - [Download Saier Studio](/en/guide/download)
  - [Launch Web Studio Preview](https://saier.yunle.fun)
  - [Desktop Guide & Building `SaierNative.app`](/en/guide/studio-guide)
    :::
