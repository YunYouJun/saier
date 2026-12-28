# Saier

[![NPM](https://img.shields.io/npm/v/saier.svg?style=flat-square)](https://www.npmjs.com/package/saier)
[![GitHub Release](https://img.shields.io/github/v/release/YunYouJun/saier?filter=studio-v*&label=Studio&style=flat-square)](https://github.com/YunYouJun/saier/releases)
[![Docs](https://img.shields.io/badge/docs-docs.saier.yunle.fun-2563eb?style=flat-square)](https://docs.saier.yunle.fun/en/)
[![CI](https://img.shields.io/github/actions/workflow/status/YunYouJun/saier/ci.yml?branch=main&label=CI&style=flat-square)](https://github.com/YunYouJun/saier/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MPL--2.0-blue?style=flat-square)](./LICENSE)

**English** | [简体中文](./README.zh-CN.md)

**Saier** is an open-source digital painting platform with two purposefully separate engine tracks:

- **Flagship Desktop · `Saier Studio` (Rust + `wgpu`)**: A ~9 MB pure-Rust native painting app engineered for low-latency pen input, 60s `.saier` autosave, `0.25px` trajectory video export, 23-tool native MCP AI collaboration (plus opt-in AI lineart cleanup & offline vectorization), Blender 5.2 live bridge, and Blender-backed 3D print/foil mockups.
- **Independent Web Engine & SDK · `Saier Web` & `saier` (TypeScript + PixiJS v8)**: A separate browser-native engine built for zero-install online sketching, Quick Watermark Workbench, OAuth 2.1 multiplayer cloud rooms, and embedding `@saier/*` packages into web applications via npm.

## Links

|                               | URL                                                                         |
| ----------------------------- | --------------------------------------------------------------------------- |
| 🏠 **Landing / Homepage**     | <https://www.yunle.fun/apps/saier>                                          |
| 🖼️ **Web App / Preview**      | <https://saier.yunle.fun>                                                   |
| 🎨 **YunMerch (云造)**        | <https://www.yunle.fun/apps/yunmerch>                                       |
| ✨ **Merch Workshop (Trial)** | <https://saier.yunle.fun/merch/>                                            |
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

- **Lightweight Native Core (Zero Electron / Zero Bundled FFmpeg)**: Full-LTO pure Rust (`~9.6 MB` macOS `.dmg`, `~4.0–4.1 MB` headless CLI, `~10 KB` Blender bridge) plus a self-contained Windows WinUI 3 package. Timelapse export cascades cleanly: FFmpeg → macOS `avconvert` / Windows MediaFoundation H.264 MP4 → built-in QuickTime `.mov`.
- **Native MCP (23 Tools) + Opt-In AI Cleanup**: Built-in headless `saier-studio mcp-stdio` connects to Claude Desktop, Cursor, or Codex CLI with MVCC `proposal/*` shadow branches (never locks `main`). Opt-in AI lineart cleanup (Gemini / local Codex CLI, OS Keychain keys) adds 120Hz Red/Blue, Overlay & Split review, offline raster-to-vector re-inking, and single-step `Cmd/Ctrl+Z` undo.
- **Large Canvas & Expressive Media**: Linear 16-bit `256×256` CoW tiles with GPU Tile Atlas, Mipmap AA, and 3-tier LZ4 paging (`10,000×10,000+`). Includes 6-band Kubelka-Munk pigment mixing, wet watercolor diffusion & Dry Layer, non-destructive Impasto relief lighting, Color Dynamics, Dual Brush, Tilt/Azimuth dynamics, SAI2 dual stabilizer (`0–15` / `S-1..S-7`), and `.myb` / `.abr` / `.saierbrush` support.
- **Pro Toolkit, Color Management & Format Interop**: Live GPU previews for 11 filters, Liquify, Perspective, and 4×4 Mesh Warp; draggable perspective/ellipse rulers; inline IME text editing; Focus Mode (`Tab`) with auto-dimming exit pill; ICC v2/v4 + Display P3 + CMYK soft proofing; read-only `.sai2` import; incremental `.saier` (60s autosave); multi-layer PSD I/O; and `studio-latest.json` auto-updates.
- **Blender Bridge & 3D Foil Mockups**: Built-in **3D Print Mockup & Foil Preview** plugin renders folded flyers, double-sided cards, and acrylic stands (gold/silver/rose gold/holographic foil & spot UV) to `.mp4` / `.png` / `.usdz` / `.blend` via headless Blender, plus **1-click per-platform latest Blender LTS install** (auto-reuses existing installs, SHA-256 verified) and live bridge ([`addons/blender-saier-bridge`](./addons/blender-saier-bridge/README.md)).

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
| **Blender Bridge & 3D Mockups**   | `saier-studio-blender-bridge.zip`                                            | ~10 KB            | Pure Python extension for live camera/pass sync and procedural 3D foil print mockup rendering (supports 1-click latest LTS install in-app)                                                                  |

[Code signing policy](./CODE_SIGNING.md) · [Windows 0.4.0 verification record](https://github.com/YunYouJun/saier/attestations/80811321)

The macOS 0.4.0 packages are signed and notarized. Windows 0.4.0 has a signed download verification record and no embedded Authenticode signature. Verify the file before installation.

---

## Web Workspace & SDK

The [merch workshop](./apps/merch/README.md) runs as a standalone responsive site for laying out illustrations, checking 3D mockups and exporting print files. It shares its template library with the studio.

- **Pixi-Agnostic Raster Engine**: `saier` is the umbrella runtime, `@saier/core` houses the renderer-independent tiled raster, brush, layer, lock-alpha, clipping, and luminance mask engine, `@saier/pixi` provides PixiJS v8 backends and touch/wheel viewport controls, `@saier/vue` provides Vue UI controls, and `@saier/shodo` is the experimental calligraphy engine.
- **Web App Features**: 21 cross-platform print & merchandise templates (`saier.print-template.v1` — badges, doujinshi spreads w/ adjustable spine, acrylic standees/keychains, postcards/shikishi/polaroids/clear cards/tickets), unified drawing trajectory recording, replay & redraw (`saier.trajectory.v1`, `.saier.trajectory.json`), Quick Watermark Workbench (`/watermark-lab`), IndexedDB local draft crash recovery, OAuth 2.1 cloud sync, and multiplayer cloud rooms.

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
  print/          # @saier/print — portable print geometry, placement and die cuts
  print-web/      # @saier/print-web — WebGL2 product mockups
  pixi/           # @saier/pixi — PixiJS v8 backends (RenderTexture + tile) & viewport
  vue/            # @saier/vue — Vue UI controls
  shodo/          # @saier/shodo — experimental calligraphy stroke engine
crates/           # Rust native engine (saier-{scene,brush,command,gpu,mcp,storage,timelapse,studio,studio-ffi})
apps/merch/         # Standalone Vue + Vite merch workshop (online trial)
apps/merch-apple/   # Native iOS / iPadOS / macOS SwiftUI Liquid Glass + Metal client (YunMerch)
apps/merch-windows/ # Native Windows WinUI 3 + Fluent 2 + DX12 client (YunMerch)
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
- **Architecture roadmap**: [`docs/design/`](./docs/design/index.md) — Web rewrite phases (`P0–P16`), [`docs/design/native-engine.md`](./docs/design/native-engine.md), and [`docs/design/release-engineering.md`](./docs/design/release-engineering.md). See also [`AGENTS.md`](./AGENTS.md).
- **Custom brushes**: [`docs/en/guide/custom-brushes.md`](./docs/en/guide/custom-brushes.md) — runtime presets, external engines, `.saierbrush` packages, and `.myb` / `.abr` import.

## Development

```bash
pnpm i
pnpm dev                        # run the Nuxt site (Web studio + /download)
pnpm dev:vue                    # lightweight Vue example sandbox
pnpm dev:merch                  # standalone merch workshop on port 5176
pnpm build:merch                # static site in apps/merch/dist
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
