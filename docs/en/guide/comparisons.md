---
title: Software Comparisons
---

# Saier vs. SAI / CSP / Photoshop / Krita / Procreate

**Saier** does not set out to clone any single painting app. Instead, it combines the **snappy stabilizer feel of SAI**, the **intuitive, UI-free timelapse focus of Procreate**, and the **open-source ethos of Krita**, while pushing four distinct architectural advantages:

1. **True Cross-Platform Reach (Web + macOS + Windows + Linux CLI)** — instant zero-install browser painting paired with an offline native desktop client;
2. **~9 MB Ultra-Light Footprint & Rust + `wgpu` Performance** — built without Electron/Chromium, bloated commercial runtimes, or bundled static FFmpeg;
3. **Native macOS desktop experience**: ships exclusively the flagship SwiftUI, AppKit, and Metal edition (`Saier-Native-macos-arm64`, macOS 15+).
4. **Native 22-Tool MCP AI Collaboration + Opt-in AI Lineart Cleanup & Vectorization + `0.25px` Trajectory Recording** — out-of-the-box AI shadow branching, optional zero-weight-bloat AI cleanup (Gemini Nano Banana 3 native transparent RGBA / local Codex CLI + 120Hz GPU Red/Blue comparison), pure-Rust raster-to-vector re-inking, plus ultra-compact pure-canvas video export.

---

## Side-by-Side Matrix

| Dimension                                    | Saier (`Web + Saier Studio`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Easy Paint Tool SAI / SAI2                                           | Clip Studio Paint (CSP)                                                    | Adobe Photoshop                                                                           | Krita                                                                                                           | Procreate                                                             |
| -------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------- | -------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| **Platform Reach**                           | **Web (any modern browser) + macOS (`arm64`) + Windows (`x64`) + Linux Headless CLI**                                                                                                                                                                                                                                                                                                                                                                                                       | Windows only (Wine/VM needed on macOS)                               | Windows / macOS / iPadOS / Android (no full Web engine)                    | Windows / macOS / iPadOS (trimmed Web edition)                                            | Windows / macOS / Linux / Android (no zero-install Web app)                                                     | iPadOS only (no macOS / Windows / Web desktop build)                  |
| **Footprint & Cold Start**                   | **~9.6 MB macOS `.dmg` / self-contained Windows WinUI 3 + DX12 / ~4 MB MCP CLI** (zero Electron or bundled FFmpeg, fast cold start)                                                                                                                                                                                                                                                                                                                                                         | A few MB, famously fast startup                                      | ~400–600 MB (assets & multi-module runtime)                                | ~2–4 GB (+ Creative Cloud background helpers), heavier cold start                         | Hundreds of MB across Qt + C++ runtimes, heavier cold start                                                     | ~300–500 MB via iPadOS App Store                                      |
| **Memory Footprint (Community Rough Range)** | Web 4K single-layer stroke test **52.0 MiB** in engine buffers. macOS SDL3 4K idle **415.94 MiB** median RSS ([measurement details](#memory-footprint--reproducible-benchmark)).                                                                                                                                                                                                                                                                                                            | ~30–80 MiB (blank 4K) / ~150–450 MiB (multi-layer)                   | ~250–500 MiB (blank 4K) / ~600–1800 MiB (multi-layer)                      | ~800–1800 MiB (blank 4K) / ~1500–4500+ MiB (history & scratch cache)                      | ~350–700 MiB (blank 4K) / ~800–2500 MiB (multi-layer)                                                           | ~100–250 MiB (blank 4K) / ~200–700 MiB (bounded by iPadOS memory cap) |
| **macOS Native UI Polish**                   | **Native-only**: flagship SwiftUI, AppKit, and Metal edition on Apple Silicon (macOS 15+).                                                                                                                                                                                                                                                                                                                                                                                                  | No native macOS build                                                | Mature desktop UI, denser multi-panel & asset chrome                       | Mature desktop UI with many UXP/CEF web-view panels                                       | Cross-platform Qt widget toolkit rather than native AppKit/SwiftUI                                              | No macOS build                                                        |
| **Engine & Brush Feel**                      | Rust + `wgpu` (16-bit linear sparse tiles + **GPU Tile Atlas + 3-tier LZ4 spill** + **Mipmap lineart AA**) + Web PixiJS v8; **SAI2 dual-mode stabilizer (`S-1..S-7` tether)**, **6-band spectral Kubelka-Munk optical mixing**, **wet/dry paper watercolor diffusion & non-destructive Impasto relief shading**, **Color Dynamics (random/pressure/velocity/FG-BG jitter) & CPU/GPU Dual Brush**, Tilt/Azimuth dynamics, GPU-accelerated 200px+ wet brushes & paper grain, 4 keymap presets | Lightweight CPU ink/blend engine with iconic stabilizer feel         | Manga screentones, vector line eraser, 3D pose figures & huge Assets store | Industry-standard retouching, Smart Objects, CMYK prepress & deep non-destructive filters | Deep C++ brush engines, CMYK, HDR & mature VFX/print pipeline                                                   | Smooth Metal touch engine with tactile brush library                  |
| **Color Management & Project Migration**     | **ICC v2/v4 (PNG/JPEG/PSD) import/export + native Display P3 + real-time CMYK soft proofing / gamut warning**; **`.sai2` native read-only import** (raster/groups/masks/21 blend modes/`liwk` vector lineart/`pers` perspective rulers), layered PSD I/O, on-canvas text editing & ruler handles; linear RGB document space (no native CMYK channel editing)                                                                                                                                | Limited sRGB / basic PSD; no native Display P3 or CMYK soft proofing | ICC / CMYK preview with proprietary `.clip` project format                 | Full ICC, native CMYK separation & multi-style rich typography                            | Full ICC, native CMYK/LAB & HDR pipelines                                                                       | Display P3 / CMYK canvas creation (iPadOS export constraints)         |
| **Trajectory Recording & Video Export**      | **Commit-driven UI-free recording + `0.25px` delta trajectory (`zstd`)**; 3-tier compact export (FFmpeg → macOS `avconvert` / Windows MediaFoundation H.264 MP4 → built-in Rust `.mov`); Web `stroke-log.v1` replay                                                                                                                                                                                                                                                                         | No built-in timelapse or trajectory recorder                         | Built-in timelapse (files grow noticeably on long sessions)                | Relies on external screen capture or timeline exports                                     | Built-in Recorder Docker (captures frame sequence; video muxing typically requires configuring external FFmpeg) | Built-in UI-free timelapse (30s / full)                               |
| **Native AI Collaboration & 3D Bridge**      | **Built-in headless `saier-studio mcp-stdio` (22 native tools incl. `raster_vectorize_to_layer`)** + MVCC `proposal/*` shadow branches (**120Hz GPU Red/Blue, Overlay & Split**) + opt-in AI lineart cleanup (Gemini Nano Banana 3 / local Codex) & pure-Rust raster-to-vector re-inking / animated inking preview + single-step `Cmd/Ctrl+Z` undo + **~10 KB Blender 5.2 Bridge**                                                                                                          | No native AI protocol or 3D camera bridge                            | Built-in 3D models/assets; no engine-level MCP protocol                    | Cloud-hosted Firefly Generative Fill; no open MVCC shadow-branch MCP for local agents     | Relies on third-party Python plugins calling external generators without engine-level MVCC branching            | No native MCP or external agent protocol                              |
| **License & Embeddable SDK**                 | **Open source (MPL-2.0)** with embeddable `saier` / `@saier/*` npm SDK for Web/Vue/React                                                                                                                                                                                                                                                                                                                                                                                                    | Proprietary commercial license                                       | Proprietary commercial license (perpetual + subscription tiers)            | Proprietary subscription software (Creative Cloud)                                        | Open source (GPL-3.0 desktop app; no browser JS/TS runtime SDK)                                                 | Proprietary commercial App (iPadOS)                                   |

---

## Detailed Comparisons

### 1. vs. SAI / SAI2: Preserving the Snap, Removing Platform & Architecture Limits

**SAI / SAI2** won generations of illustrators with tiny memory footprints, instant launch times, and rock-solid `S-1..S-7` pull-string stabilization.

- **What Saier keeps**: Instant cold start (pure-Rust native engine, `~9.6 MB` macOS `.dmg`), **SAI2 dual-mode stabilization (`0–15` weighted smoothing + `S-1..S-7` pull-string)**, an opt-in **SAI2 keymap preset** (including classic `D` to deselect), and Luminance-to-Transparency lineart workflows.
- **What Saier adds & surpasses**:
  1. **Direct `.sai2` Read-Only Import with Zero Migration Friction**: Open or drag-and-drop native `.sai2` projects directly—decoding raster layers, groups, masks, opacity, lock alpha, watercolor fringe, 21 blend modes, vector pen (`liwk`) lineart, and perspective/ellipse/parallel rulers (`pers`) with a structured compatibility report (kept strictly **read-only import** to protect original files; continuing work saves as `.saier` or exports to `.psd`);
  2. **Native macOS & Browser + Built-in Timelapse**: First-class Apple Silicon Metal execution and zero-install Web canvas without Wine wrappers or VMs, plus commit-driven UI-free timelapse and zero-FFmpeg hardware MP4 export;
  3. **Canvas Visual Quality, Large-Canvas GPU Paging & Physical Media**: Adds an incremental **Mipmap pyramid** for crisp downscaled/rotated lineart, **on-canvas draggable perspective/ellipse ruler handles** with single-step undo, full **Tilt/Azimuth chisel-edge dynamics**, **Color Dynamics (random/pressure/velocity/FG-BG jitter) & CPU/GPU-parity Dual Brush (4 blend modes + `.saierbrush` custom secondary tip round-trip)**, CPU/GPU-parity **6-band spectral Kubelka-Munk optical pigment mixing** (natural yellow + blue → green), **paper-guided wet/dry watercolor diffusion, granulation & coffee-ring backrun (with undoable Dry Layer) plus non-destructive Impasto 3D normal relief shading (oil & palette knife presets with live lighting)**, **GPU Tile Atlas + 3-tier LZ4 spill** (10,000×10,000+ multi-layer canvases without single-texture caps), **on-canvas IME text editing** with rotate/resize handles, and **ICC v2/v4 / Display P3 / CMYK soft proofing**;
  4. **Modern Windows Native Polish & Open Safety**: Adds dual-stack `wintab32.dll` + Windows Ink high-rate stylus capture, instant COM file dialogs, full-alpha PNG/`CF_DIBV5` OS clipboard round-tripping (no more black/white backgrounds on transparent copy-paste), single-instance Explorer tab routing, 60s `.saier` SQLite WAL autosave, `.myb` / `.abr` / `.saierbrush` import, offline pure-Rust lineart vectorization, and 22-tool native MCP AI collaboration with opt-in lineart cleanup.

### 2. vs. Procreate: Pure-Canvas Timelapse Everywhere

**Procreate** proved how liberating clean, UI-free timelapse playback and focused canvases can feel—but remains locked to iPad hardware.

- **Shared philosophy**:
  1. **Commit-driven UI-free background timelapse** keeps 240Hz drawing completely unblocked, stripping out canvas zoom/pan jitter, panels, and discarded AI drafts;
  2. Clean canvas-first ergonomics (`Tab` pure canvas toggle, `H` horizontal flip check, floating reference window, cel animation onion skin, and on-canvas perspective/ellipse ruler handles).
- **Where Saier goes further**:
  1. **Desktop Tablets + Browsers + Open Files**: Paint on macOS, Windows tablets, or any browser with content-addressed `.saier` databases, layered PSD I/O, `.sai2` read-only import, and Display P3 / ICC v2/v4 color management;
  2. **Sub-10 MB Native Binary + Native MCP**: Standard JSON-RPC MCP tool calls let coding/creative agents assist on isolated shadow branches that you inspect via split curtain before merging.

### 3. vs. Krita: Lightweight Speed, Optical Mixing & Engine-Level MCP

**Krita** is an extraordinary open-source powerhouse—if you need **native CMYK/HDR channel editing, deep non-destructive filter stacks, Python scripting, and decades of plug-in maturity**, Krita remains broader. Saier optimizes for speed, modern GPU paging, and AI-native workflows:

- **Order-of-Magnitude Smaller Footprint**: Krita ships hundreds of megabytes of C++/Qt dependencies. `Saier Studio` compiles pure Rust + `wgpu` without bundling static FFmpeg, keeping macOS SwiftUI + Metal `.dmg` at **~9.6 MB** and headless CLI/MCP binaries around **~4 MB** (while Windows ships a self-contained WinUI 3 + DX12 package with zero runtime prerequisites).
- **GPU Tile Atlas Paging & Real-Time Brush/Filter Previews**: For 4K–10K multi-layer canvases and 200px+ wet brushes, Saier combines a **GPU Tile Atlas + 3-tier LZ4 spill** with **WGSL Compute wet mixing, textured brushes, and real-time GPU previews for 11 filters, Liquify, and 4×4 Mesh Warp**, paired with zero-LUT **6-band spectral Kubelka-Munk optical pigment mixing** (CPU + GPU parity) and **ICC v2/v4 + Display P3 + real-time CMYK soft proofing**.
- **Native macOS Desktop Shell (`apps/macos`)**: Cross-platform toolkits often feel foreign on macOS. Saier's [`apps/macos`](https://github.com/YunYouJun/saier/blob/main/apps/macos/README.md) (download as `Saier-Native-macos-arm64` or build with `pnpm studio:macos:native`) pairs **SwiftUI + AppKit (`NSApp.mainMenu`, floating `NSPanel` palettes) + Metal `CAMetalLayer`** directly over the Rust `wgpu` engine for crisp native macOS behavior.
- **Embeddable Web Runtime & MVCC AI Shadow Branches**: `@saier/core` + `@saier/pixi` power a zero-install Web studio and reusable npm packages, while native MCP builds MVCC `proposal/*` isolation directly into the command and tile engine.

### 4. vs. Clip Studio Paint (CSP): Focused Canvas & Open Ecosystem Over Heavy Comic Suites

**Clip Studio Paint (CSP)** is the production staple for commercial manga and illustration, backed by **screentones, vector line erasers, panel/page layout tools, poseable 3D figures, and an enormous Assets marketplace**.

- **When CSP remains the right choice**: If your daily pipeline depends on multi-page manga layouts, screentones, or official Assets packs, CSP stays unmatched in specialized comic tooling.
- **Where Saier differentiates**:
  1. **Sub-10 MB & Open Source (MPL-2.0)**: `Saier Studio` stays around **~9 MB** with zero recurring subscriptions or paid major-version upgrades, while still shipping a **Vector Intersection Eraser**, **on-canvas perspective/ellipse ruler handles**, **on-canvas direct text editing**, **6-band Kubelka-Munk optical pigment mixing**, and **GPU Tile Atlas + real-time GPU 200px+ wet brush / Liquify / Mesh Warp previews**;
  2. **Low-Friction Migration & Color-Managed Interop**: Ships an opt-in **CSP keymap preset**, `.abr`/`.myb` brush import, **`.sai2` native read-only import**, and **layered PSD I/O with ICC/Display P3 + CMYK soft proofing** — sketch or record clean timelapses in Saier, then hand off to CSP for final screentoning or layout if needed;
  3. **~10 KB Blender 5.2 Bridge**: Rather than bundling a heavy built-in 3D renderer, Saier syncs live camera angles, horizons, and depth directly from Blender via a ~10 KB extension;
  4. **Web SDK + Engine-Level MCP**: Embeddable in browsers via npm, with native 22-tool MCP collaboration and deterministic pure-Rust lineart vectorization built directly into the Rust engine.

### 5. vs. Adobe Photoshop: Stripping Prepress Overhead for Pure Painting & Open AI Agents

**Adobe Photoshop** is the industry standard for **commercial photo retouching, Smart Objects, native CMYK channel separation, multi-style/path typography, and non-destructive filter pipelines**. For pure illustration and sketching, however, that breadth brings multi-gigabyte installs, Creative Cloud background helpers, and ongoing subscription costs.

- **What Saier strips away**:
  1. **Multi-GB Suite → ~9 MB Native Engine**: No Creative Cloud daemon, no heavy UXP/CEF panel overhead, instant cold start, and restrained memory use on 4K–10K canvases via **GPU Tile Atlas + 3-tier LZ4 memory paging** and **real-time GPU filter/liquify/mesh-warp previews**;
  2. **Zero Subscription Lock-In**: Open-source MPL-2.0 core that individual artists and engineering teams can inspect, build, or embed freely.
- **How Saier still fits your pipeline**:
  1. Built-in **Photoshop keymap preset**, `.abr` brush import, **on-canvas IME text editing** with rotate/resize handles, **ICC v2/v4 (PNG/JPEG/PSD) + Display P3 + real-time CMYK soft proofing** (gamut warning & paper white simulation), and **multi-layer PSD I/O** let you move artwork cleanly into Photoshop whenever native CMYK channel separation or multi-style commercial compositing is needed;
  2. Instead of closed cloud-only generative fill, Saier exposes **22 native MCP tools over MVCC `proposal/*` branches** plus an opt-in AI lineart cleanup workflow (Gemini Nano Banana 3 / local Codex CLI) so any local or preferred AI agent can collaborate safely without touching your `main` canvas.

---

## Memory Footprint & Reproducible Benchmark

Artists frequently ask how painting apps compare on 4K canvas memory. To be completely transparent: **third-party figures below are rough community-reported ranges (`community-estimate`), not same-machine benchmarks** — actual RAM depends on OS (macOS unified memory vs. Windows Working Set), bit depth (8-bit vs. 16-bit), undo depth, active panels, and whether timelapse recording is enabled.

<SaierMemoryPlayground />

| App / Engine                               | Platform                | Installer Size                      | S1: Blank 4K (4096²) Idle                                               | S2: Active 4K (10 Layers / 25 Undo) | S3: Sustained 4K (20 Layers + Recording)   | Source Type                         |
| ------------------------------------------ | ----------------------- | ----------------------------------- | ----------------------------------------------------------------------- | ----------------------------------- | ------------------------------------------ | ----------------------------------- |
| **Saier Web (`@saier/core` tiled engine)** | Browser (Chromium)      | Zero-install                        | Sparse tiles allocated on touch                                         | Pending                             | Pending                                    | Single-layer stroke benchmark below |
| **Saier Studio (`Rust + wgpu`)**           | macOS / Windows         | See [downloads](/en/guide/download) | Apple Silicon SDL3 0.1.0 **415.94 MiB median, 563.80 MiB sampled peak** | Pending                             | Pending                                    | Local process RSS                   |
| **Easy Paint Tool SAI / SAI2**             | Windows                 | ~3–10 MB                            | ~30–80 MiB                                                              | ~150–450 MiB                        | ~250–600 MiB                               | Community rough estimate            |
| **Procreate**                              | iPadOS                  | ~300–500 MB                         | ~100–250 MiB                                                            | ~200–700 MiB                        | ~350–900 MiB (bounded by iPadOS layer cap) | Community rough estimate            |
| **Clip Studio Paint (CSP)**                | macOS / Windows         | ~400–600 MB                         | ~250–500 MiB                                                            | ~600–1800 MiB                       | ~900–2400+ MiB (with 3D / timelapse)       | Community rough estimate            |
| **Krita**                                  | macOS / Windows / Linux | ~250–450 MB                         | ~350–700 MiB                                                            | ~800–2500 MiB                       | ~1200–3200+ MiB                            | Community rough estimate            |
| **Adobe Photoshop**                        | macOS / Windows         | ~2–4 GB (+ CC)                      | ~800–1800 MiB                                                           | ~1500–4500+ MiB                     | ~2500–6000+ MiB (history & scratch)        | Community rough estimate            |

**Test conditions.** The 4K desktop result uses a local SDL3/egui 0.1.0 build on an Apple M1 Pro (32 GiB, macOS 26.6.2). We opened a blank 4096×4096 project with one raster layer, waited five seconds, and sampled the process every 500 ms for ten seconds. The release candidate and the flagship SwiftUI edition still need measurements under these conditions.

The same Mac recorded **2582.61 MiB** peak RSS for the separate 8192×8192 headless self-check. This workload includes GPU initialization, painting, compositing, canvas capture, and project I/O. A Windows Vulkan self-check previously recorded **208.67 MiB** peak Working Set. The platforms, metrics, and builds differ, so each result serves as its own baseline.

The Web core's **52.0 MiB** comes from a separate 4K single-layer engine buffer estimate (32 strokes, four touched tiles, and a 25-step undo cap). Browser memory was separately reported at about 87.45 MiB. [Web baseline](/design/performance-baseline/latest) · [Process memory measurements](/design/performance-baseline/memory-report)

### Run Side-by-Side Measurements Yourself

The repo includes a zero-dependency memory benchmark harness ([`scripts/memory-benchmark.mjs`](https://github.com/YunYouJun/saier/blob/main/scripts/memory-benchmark.mjs)) to sample live RSS / Working Set on your own hardware under standardized 4K scenarios and regenerate the report:

```bash
# 1. Regenerate docs/design/performance-baseline/memory-report.md from JSON
pnpm perf:memory --report

# 2. Sample any running painting app over 10s and save to the report
pnpm perf:memory --sample-process saier-studio --app "Saier Studio" --scenario S1-idle-4k --duration 10 --save
pnpm perf:memory --sample-process "Clip Studio Paint" --app "CSP" --scenario S2-active-4k-10layers --duration 10 --save

# 3. Capture Saier Studio headless self-check peak RSS / Working Set (macOS / Linux / Windows)
pnpm perf:memory --run-saier-self-check --save
```

See [Performance Baseline](/design/performance-baseline/README) and the generated [Memory Comparison & Benchmark Report](/design/performance-baseline/memory-report) for full schema and recorded runs.

---

::: tip Choosing the Right Tool

- Choose **Clip Studio Paint (CSP)** when you rely heavily on **commercial manga screentones, page/panel layout, vector line erasers, and the official Assets marketplace**.
- Choose **Adobe Photoshop** or **Krita** when you need **commercial photo retouching, Smart Objects, CMYK prepress, and deep non-destructive filter stacks**.
- Choose **Procreate** when your primary workflow is **portable Apple Pencil sketching on iPad**.
- Choose **Saier** when you want an **open-source, sub-10 MB pure-Rust + `wgpu` painting studio (plus zero-install Web canvas)** with SAI2-style stabilization, SAI2/CSP/PS keymap presets, compact trajectory/MP4 export, native macOS UI integration, and built-in MCP AI collaboration — with layered PSD round-tripping whenever you hand off to CSP or Photoshop:
  - [Download Saier Studio](/en/guide/download)
  - [Launch Web Studio Preview](https://saier.yunle.fun)
  - [Desktop Guide (`Saier.app`)](/en/guide/studio-guide)
    :::
