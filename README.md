# Saier

[![NPM](https://img.shields.io/npm/v/saier.svg?style=flat-square)](https://www.npmjs.com/package/saier)
[![GitHub Release](https://img.shields.io/github/v/release/YunYouJun/saier?filter=studio-v*&label=Studio&style=flat-square)](https://github.com/YunYouJun/saier/releases)
[![Docs](https://img.shields.io/badge/docs-docs.saier.yunle.fun-2563eb?style=flat-square)](https://docs.saier.yunle.fun/en/)
[![CI](https://img.shields.io/github/actions/workflow/status/YunYouJun/saier/ci.yml?branch=main&label=CI&style=flat-square)](https://github.com/YunYouJun/saier/actions/workflows/ci.yml)
[![Rust CI](https://img.shields.io/github/actions/workflow/status/YunYouJun/saier/rust.yml?branch=main&label=Rust&style=flat-square)](https://github.com/YunYouJun/saier/actions/workflows/rust.yml)
[![License](https://img.shields.io/badge/license-MPL--2.0-blue?style=flat-square)](./LICENSE)

**English** | [简体中文](./README.zh-CN.md)

**Saier** is an open-source digital painting platform with two purposefully separate engine tracks:

- **Flagship Desktop · `Saier Studio` (Rust + `wgpu`)**: A ~9 MB pure-Rust native painting application engineered for low-latency pen input, 60s `.saier` autosave, `0.25px` trajectory video export, 22-tool native MCP AI collaboration (plus opt-in AI lineart cleanup & offline vectorization), and live Blender 5.2 camera sync.
- **Independent Web Engine & SDK · `Saier Web` & `saier` (TypeScript + PixiJS v8)**: A separate browser-native engine built for zero-install online sketching, Quick Watermark Workbench, OAuth 2.1 multiplayer cloud rooms, and embedding `@saier/*` packages into web applications via npm.

## Links

|                               | URL                                                                         |
| ----------------------------- | --------------------------------------------------------------------------- |
| 🏠 **Landing / Homepage**     | <https://www.yunle.fun/apps/saier>                                          |
| 🖼️ **Web App / Preview**      | <https://saier.yunle.fun>                                                   |
| 💻 **Native Client Download** | <https://saier.yunle.fun/download>                                          |
| 📦 **GitHub Releases**        | <https://github.com/YunYouJun/saier/releases>                               |
| 📖 **Docs**                   | <https://docs.saier.yunle.fun/en/> (mirror: <https://saier-docs.pages.dev>) |
| 📦 **npm**                    | <https://www.npmjs.com/package/saier>                                       |

> The production Nuxt app (`site/`) is deployed on EdgeOne Pages.
> Cloudflare Pages hosts the VitePress docs (`docs/`) and the app mirror at <https://saier.pages.dev>.
> These deployments follow this repository's `main` branch. The app mirror has separate feature configuration.

---

## Saier Studio (Native Desktop Client)

Built with Rust + `wgpu` (Metal / Vulkan / DX12) for low-latency pen sessions, large canvases, and AI-native collaboration:

### Native Desktop Targets

- **macOS Flagship (`apps/macos` + `crates/saier-studio-ffi` → `Saier.app`)**: Native SwiftUI + AppKit (`NSApp.mainMenu` & floating `NSPanel` utility windows) + `CAMetalLayer` / `wgpu` for Apple Silicon (macOS 15+).
- **Windows Flagship (`apps/windows` + `crates/saier-studio-ffi` → `SaierWin.exe`)**: Self-contained native WinUI 3 + Fluent 2 + DX12 `SwapChainPanel` with 240Hz+ `CoreIndependentInputSource` ink and Wintab fallback.
- **Linux / Cross-Platform Source Shell (`crates/saier-studio`)**: Rust + `SDL3` + `wgpu` + `egui` workspace and headless MCP CLI (`saier-studio mcp-stdio`).

### Core Native Capabilities

- **Lightweight Native Engines (Zero Electron / Zero Bundled FFmpeg)**: Compiled with full-LTO pure Rust (`~9.6 MB` macOS `.dmg`, `~4.0–4.1 MB` headless MCP CLI, `~10 KB` Blender bridge) and a zero-prerequisite self-contained WinUI 3 Windows package (`.exe` / `.zip`). Bundles zero Electron/Chromium bloat or static FFmpeg (timelapse export uses a 3-tier cascade: FFmpeg → macOS `avconvert` / Windows MediaFoundation hardware H.264 MP4 → built-in QuickTime `.mov`), enabling instant cold start.
- **Native MCP Protocol · 23 Built-in Tools + Opt-In AI Cleanup & Lineart Vectorization**: Built-in headless JSON-RPC 2.0 MCP server (`saier-studio mcp-stdio`, including `raster_vectorize_to_layer` and `recording_import`) connects directly to Claude Desktop, Cursor, or Codex CLI with no third-party bridge needed. Also includes an opt-in, zero-weight-bloat **AI Lineart Cleanup** workflow (unified Gemini Nano Banana 3 native-alpha & local Codex CLI providers, OS Keychain/CredMan secret storage) with **120Hz GPU Red/Blue, Overlay & Split** shadow-branch review, anti-drift alignment, **pure-Rust deterministic raster-to-vector re-inking & skippable animated inking preview**, single-step `Cmd/Ctrl+Z` rollback, and clean timelapse exclusion.
- **GPU Tile Atlas, Mipmap AA & 3-Tier LZ4 Spill**: Linear 16-bit `256×256` CoW sparse tile pool backed by a GPU Tile Atlas and `CpuResident → CompressedLz4 → Evicted` 3-tier memory paging (supporting 10,000×10,000+ multi-layer canvases beyond single-texture limits), plus incremental Mipmap pyramid AA for crisp downscaled and rotated lineart.
- **Optical Pigment Mixing, Wet Watercolor Diffusion, Impasto Relief & Color Dynamics / Dual Brush**: CPU/GPU-parity 6-band spectral Kubelka-Munk optical pigment mixing (natural yellow + blue → green with zero proprietary LUTs), paper-guided wet/dry watercolor capillary diffusion, granulation, coffee-ring backrun & undoable Dry Layer, non-destructive 3D normal-mapped Impasto oil & palette knife relief shading with live document lighting, deterministic Color Dynamics (random/pressure/velocity/FG-BG jitter) & Dual Brush secondary tip masking (4 blend modes across CPU & GPU with `.saierbrush` round-trip), full Tilt/Azimuth brush dynamics, SAI2 dual-mode stabilizer (`0–15` weighted smoothing + `S-1..S-7` pull-string), GPU-accelerated textured/200px+ wet brushes, paper textures, and `.myb` / `.abr` / `.saierbrush` support.
- **Pro Illustration Toolkit & Direct Canvas Editing**: Real-time GPU preview for 11 filters, Liquify, Perspective, and 4×4 Mesh Warp; interactive on-canvas perspective/ellipse ruler handles; on-canvas direct text editing (IME preedit, variable font weights, rotate/resize handles); Reference Window, Cel Animation with Onion Skin, gap-closing Flood Fill, and CSP-style Vector Intersection Eraser.
- **Full Color Management & CMYK Soft Proofing**: ICC v2/v4 profile reading and embedding for PNG/JPEG/PSD, working profiles (`sRGB` / `Display P3` / `Adobe RGB` / `Rec.2020`), native Display P3 rendering, and real-time CMYK soft proofing (`Japan Color 2001`, `FOGRA39`, `SWOP v2`, `Uncoated Newsprint`) with gamut warning and paper white simulation.
- **`.sai2` Read-Only Import, Projects, Timelapse & 3D Bridge**: Direct `.sai2` read-only import (raster layers, groups, masks, 21 blend modes, vector pen `liwk` lineart & `pers` perspective rulers with compatibility report; saved back as `.saier` or `.psd`), incremental SQLite WAL `.saier` storage with 60s autosave & crash recovery, multi-layer PSD import/export, commit-driven UI-free timelapse export, live Blender 5.2 LTS bridge ([`addons/blender-saier-bridge`](./addons/blender-saier-bridge/README.md)), and built-in `studio-latest.json` auto-updater.

### Downloads

- **Web Download Portal**: <https://saier.yunle.fun/download> (auto-detects your OS and shows sizes + SHA-256 digests)
- **App Homepage**: <https://www.yunle.fun/apps/saier>
- **All Releases & Assets**: <https://github.com/YunYouJun/saier/releases>
- **Release Manifest (`app-release-manifest.v1`)**: <https://dl.yunle.fun/saier/studio-latest.json>

| Platform / Component              | Artifact                                                                     | Approx. Size      | Notes                                                                                                                                                                                                       |
| --------------------------------- | ---------------------------------------------------------------------------- | ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **macOS (Apple Silicon `arm64`)** | `Saier-Native-macos-arm64.dmg` / `.zip`                                      | ~9.6 MB / ~9.4 MB | Native SwiftUI + AppKit + Metal `Saier.app` (macOS 15+, statically linked `saier-studio-ffi`)                                                                                                               |
| **Windows (`x86_64`)**            | `Saier-Studio-windows-x86_64-setup.exe`<br>`Saier-Studio-windows-x86_64.zip` | Self-contained    | Native WinUI 3 + DX12 installer (`setup.exe` registers `.saier` / `.saierbrush` / `.psd` / `.sai2` with single-instance opening); extract the entire portable `.zip` into one folder and run `SaierWin.exe` |
| **Headless CLI / MCP Server**     | `saier-studio-cli-linux-x86_64.tar.gz` / `windows-x86_64.zip`                | ~4.1 MB / ~4.0 MB | Headless MCP stdio server (`saier-studio mcp-stdio`, 23 native tools)                                                                                                                                       |
| **Blender 5.2 LTS Bridge**        | `saier-studio-blender-bridge.zip`                                            | ~10 KB            | Pure Python stdlib extension for live camera perspective, viewport/render passes & bidirectional pull                                                                                                       |

[Code signing policy](./CODE_SIGNING.md) · [Windows 0.4.0 verification record](https://github.com/YunYouJun/saier/attestations/80811321)

The macOS 0.4.0 packages are signed and notarized. Windows 0.4.0 has a signed download verification record and no embedded Authenticode signature. Verify the file before installation.

---

## Web Workspace & SDK

- **Pixi-Agnostic Raster Engine**: `saier` is the umbrella runtime, `@saier/core` houses the renderer-independent tiled raster, brush, layer, lock-alpha, clipping, and luminance mask engine, `@saier/pixi` provides PixiJS v8 backends and touch/wheel viewport controls, `@saier/vue` provides Vue UI controls, and `@saier/shodo` is the experimental calligraphy engine.
- **Web App Features**: Unified drawing trajectory recording, replay & redraw (`saier.trajectory.v1`, `.saier.trajectory.json`), Quick Watermark Workbench (`/watermark-lab`), IndexedDB local draft crash recovery, OAuth 2.1 cloud sync, and multiplayer cloud rooms.

### Usage

```bash
pnpm add saier
```

```ts
import { createPainter } from 'saier'

const painter = createPainter({
  // PIXI.Application view
  view: document.querySelector('#canvas') as HTMLCanvasElement,
  size: { width: 800, height: 600 },
})

await painter.init()
painter.useTool('brush')
```

### Legacy package name

`pixi-painter` is the previous npm package name. New integrations should install `saier`; `pixi-painter` is kept only as a deprecated compatibility alias.

---

## Monorepo Layout

```text
packages/
  saier/          # umbrella library (painter, board, brush, eraser, layers, history; re-exports core + pixi)
  core/           # @saier/core — Pixi-agnostic raster engine
  pixi/           # @saier/pixi — PixiJS v8 backends (RenderTexture + tile) & viewport
  vue/            # @saier/vue — Vue UI controls
  shodo/          # @saier/shodo — experimental calligraphy stroke engine
crates/           # Rust native engine (saier-{scene,brush,command,gpu,mcp,storage,timelapse,studio,studio-ffi})
apps/macos/     # Native macOS SwiftUI + AppKit + Metal desktop shell (links saier-studio-ffi)
apps/windows/   # Native Windows WinUI 3 + Fluent 2 + DX12 desktop shell (links saier-studio-ffi)
addons/           # Blender 5.2 LTS live bridge extension (addons/blender-saier-bridge)
schemas/          # Shared TS <-> Rust JSON schemas (MCP, presets, project, release manifest)
site/             # Nuxt 4 web studio & /download page (see site/README.md)
docs/             # VitePress bilingual documentation (zh-CN + en-US)
examples/         # Vue / React integration examples
```

## Documentation

- **Guide & Design docs**: <https://docs.saier.yunle.fun/en/> — or run `pnpm docs:dev` (VitePress site under [`docs/`](./docs))
- **Client Downloads Guide**: [`docs/en/guide/download.md`](./docs/en/guide/download.md) — installers, SHA-256 verification, and building native clients from source.
- **Saier Studio Desktop Guide**: [`docs/en/guide/studio-guide.md`](./docs/en/guide/studio-guide.md) — shortcut schemes (`Saier` / `SAI2` / `CSP` / `Photoshop`), `.saier` autosave, PSD I/O, and timelapse MP4 export.
- **MCP AI Collaboration Guide**: [`docs/en/guide/mcp-agent.md`](./docs/en/guide/mcp-agent.md) — wiring `saier-studio mcp-stdio` into Claude Desktop / Cursor / Codex CLI and MVCC shadow-branch review.
- **Blender 5.2 Live Bridge Guide**: [`docs/en/guide/blender-bridge.md`](./docs/en/guide/blender-bridge.md) — extension setup, live viewport/Freestyle passes, and perspective sync.
- **Features & Showcase**: [`docs/en/guide/features.md`](./docs/en/guide/features.md) — dual-track Web + Studio capabilities overview.
- **Architecture roadmap**: [`docs/design/`](./docs/design/index.md) — Web rewrite phases (`P0–P15`), [`docs/design/native-engine.md`](./docs/design/native-engine.md), and [`docs/design/release-engineering.md`](./docs/design/release-engineering.md). See also [`AGENTS.md`](./AGENTS.md).
- **Custom brushes**: [`docs/en/guide/custom-brushes.md`](./docs/en/guide/custom-brushes.md) — runtime presets, external engines, `.saierbrush` packages, and `.myb` / `.abr` import.

## Development

```bash
pnpm i
pnpm dev                        # run the Nuxt site (Web studio + /download)
pnpm dev:vue                    # lightweight Vue example sandbox
pnpm docs:dev                   # VitePress docs site
pnpm rust:check                 # cargo fmt + clippy + test --workspace
pnpm studio:desktop             # run native SDL3 + wgpu + egui desktop studio
pnpm studio:macos:bundle        # bundle native SwiftUI + Metal macOS SaierNative.app
pnpm studio:macos:native        # build FFI & run native macOS SwiftUI app
pnpm studio:macos:native:bundle # alias of studio:macos:bundle
pnpm studio:mcp                 # run headless native MCP stdio server
```

## License

MPL-2.0 ❤ [YunYouJun](https://github.com/YunYouJun)
