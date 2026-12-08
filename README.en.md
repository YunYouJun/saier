# Saier

[![NPM](https://img.shields.io/npm/v/saier.svg?style=flat-square)](https://www.npmjs.com/package/saier)
[![GitHub Release](https://img.shields.io/github/v/release/YunYouJun/saier?filter=studio-v*&label=Studio&style=flat-square)](https://github.com/YunYouJun/saier/releases)
[![Docs](https://img.shields.io/badge/docs-docs.saier.yunle.fun-2563eb?style=flat-square)](https://docs.saier.yunle.fun/en/)
[![CI](https://img.shields.io/github/actions/workflow/status/YunYouJun/saier/ci.yml?branch=main&label=CI&style=flat-square)](https://github.com/YunYouJun/saier/actions/workflows/ci.yml)
[![Rust CI](https://img.shields.io/github/actions/workflow/status/YunYouJun/saier/rust.yml?branch=main&label=Rust&style=flat-square)](https://github.com/YunYouJun/saier/actions/workflows/rust.yml)
[![License](https://img.shields.io/badge/license-MPL--2.0-blue?style=flat-square)](./LICENSE)

[简体中文](./README.md) | **English**

**Saier** is YunLeFun's open-source digital painting platform with two purposefully separate engine tracks:

- **Flagship Desktop · `Saier Studio` (Rust + `wgpu`)**: A ~9 MB pure-Rust native painting application engineered for low-latency pen input, 60s `.saier` autosave, `0.25px` trajectory video export, 21-tool native MCP AI collaboration, and live Blender 5.2 camera sync.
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

### Two Native Desktop Targets

- **Cross-Platform Desktop (`crates/saier-studio` → `Saier.app` / `saier-studio.exe`)**: Rust + `SDL3` native tablet pen input + `wgpu` + `egui` workspace, shipped with prebuilt macOS & Windows installers on GitHub Releases.
- **Native macOS Shell (`apps/macos` + `crates/saier-studio-ffi` → `SaierNative.app`)**: SwiftUI + AppKit (`NSApp.mainMenu` & floating `NSPanel` utility windows) + `CAMetalLayer` / `wgpu`, available to build and bundle from source (see [`apps/macos/README.md`](./apps/macos/README.md)).

### Core Native Capabilities

- **~9 MB Ultra-Light Native Binary (Zero Electron / Zero Bundled FFmpeg)**: Compiled with full-LTO pure Rust (`~9.6 MB` macOS `.dmg`, `~8.7 MB` Windows `.zip`, `~4.0–4.1 MB` headless MCP CLI, `~10 KB` Blender bridge). Bundles `SDL3` without Electron/Chromium bloat or static FFmpeg (timelapse export uses a 3-tier cascade: FFmpeg → macOS `avconvert` → built-in QuickTime `.mov`), enabling instant cold start.
- **Native MCP Protocol · 21 Built-in Tools**: Built-in headless JSON-RPC 2.0 MCP server (`saier-studio mcp-stdio`) connects directly to Claude Desktop, Cursor, or Codex CLI with no third-party bridge needed. AI always draws on isolated MVCC `proposal/*` shadow branches—never locking human `main`—with split-curtain/overlay review, single-step `Cmd/Ctrl+Z` rollback, and clean timelapse exclusion for discarded drafts.
- **High-Throughput Raster & Brush Engine**: Linear 16-bit `256×256` CoW sparse tile pool, `wgpu` WGSL Compute brushes, SAI2 dual-mode stabilizer (`0–15` weighted smoothing + `S-1..S-7` pull-string) with centripetal Catmull-Rom curve smoothing, wet watercolor mixing, smudge, paper textures, and `.myb` / `.abr` / `.saierbrush` brush support.
- **Pro Illustration Toolkit**: Liquify, 4×4 Mesh Warp, Tone Curves, Reference Window, Cel Animation with Onion Skin, Perspective Guides, reference-layer gap-closing Flood Fill, and CSP-style Vector Intersection Eraser.
- **Projects, Clean Timelapse & 3D Bridge**: Incremental SQLite WAL `.saier` project storage with 60s background autosave & crash recovery, multi-tab workspace, multi-layer PSD import/export (preserving groups and masks), commit-driven UI-free background timelapse export, live Blender 5.2 LTS camera/pass sync ([`addons/blender-saier-bridge`](./addons/blender-saier-bridge/README.md)), and built-in `studio-latest.json` auto-updater with SHA-256 verification and an opt-out switch.

### Downloads

- **Web Download Portal**: <https://saier.yunle.fun/download> (auto-detects your OS and shows sizes + SHA-256 digests)
- **App Homepage**: <https://www.yunle.fun/apps/saier>
- **All Releases & Assets**: <https://github.com/YunYouJun/saier/releases>
- **Release Manifest (`app-release-manifest.v1`)**: <https://cdn.jsdelivr.net/gh/YunYouJun/saier@release-meta/studio-latest.json>

| Platform / Component              | Artifact                                                      | Approx. Size      | Notes                                                                                                                                                                            |
| --------------------------------- | ------------------------------------------------------------- | ----------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **macOS (Apple Silicon `arm64`)** | `Saier-Studio-macos-arm64.dmg` / `.zip`                       | ~9.6 MB / ~9.4 MB | Prebuilt self-contained `Saier.app` (Rust + `wgpu` Metal + bundled `SDL3` + `egui`); native SwiftUI shell (`apps/macos`) can be built from source via `pnpm studio:macos:native` |
| **Windows (`x86_64`)**            | `Saier-Studio-windows-x86_64.zip`                             | ~8.7 MB           | Portable archive containing `saier-studio.exe` and `SDL3.dll` (keep both in the same folder)                                                                                     |
| **Headless CLI / MCP Server**     | `saier-studio-cli-linux-x86_64.tar.gz` / `windows-x86_64.zip` | ~4.1 MB / ~4.0 MB | Headless MCP stdio server (`saier-studio mcp-stdio`, 21 native tools)                                                                                                            |
| **Blender 5.2 LTS Bridge**        | `saier-studio-blender-bridge.zip`                             | ~10 KB            | Pure Python stdlib extension for live camera perspective, viewport/render passes & bidirectional pull                                                                            |

> **First-Launch Notes (Unsigned MVP Build)**:
>
> - **macOS Gatekeeper**: Right-click `Saier.app` → **Open** (or **System Settings → Privacy & Security → Open Anyway**), or run `xattr -cr /Applications/Saier.app`.
> - **Windows SmartScreen**: Extract the full `.zip` (keep `saier-studio.exe` and `SDL3.dll` in the same folder), then click **More info → Run anyway**.

---

## Web Workspace & SDK

- **Pixi-Agnostic Raster Engine**: `saier` is the umbrella runtime, `@saier/core` houses the renderer-independent tiled raster, brush, layer, lock-alpha, clipping, and luminance mask engine, `@saier/pixi` provides PixiJS v8 backends and touch/wheel viewport controls, `@saier/vue` provides Vue UI controls, and `@saier/shodo` is the experimental calligraphy engine.
- **Web App Features**: Semantic stroke recording & isolated replay (`saier.stroke-log.v1`), Quick Watermark Workbench (`/watermark-lab`), IndexedDB local draft crash recovery, OAuth 2.1 (`auth.yunle.fun`) + `storage.yunle.fun` cloud sync, and multiplayer cloud rooms.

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
apps/macos/       # Native macOS SwiftUI + AppKit + Metal desktop shell (links saier-studio-ffi)
addons/           # Blender 5.2 LTS live bridge extension (addons/blender-saier-bridge)
schemas/          # Shared TS <-> Rust JSON schemas (MCP, presets, project, release manifest)
site/             # Nuxt 4 web studio & /download page (see site/README.md)
docs/             # VitePress bilingual documentation (zh-CN + en-US)
examples/         # Vue / React integration examples
```

## Documentation

- **Guide & Design docs**: <https://docs.saier.yunle.fun/en/> — or run `pnpm docs:dev` (VitePress site under [`docs/`](./docs))
- **Client Downloads Guide**: [`docs/en/guide/download.md`](./docs/en/guide/download.md) — installers, SHA-256 verification, and building from source.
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
pnpm studio:macos:bundle        # bundle localized macOS Saier.app (SDL3 + egui)
pnpm studio:macos:native        # build FFI & run native macOS SwiftUI app
pnpm studio:macos:native:bundle # bundle native SwiftUI SaierNative.app
pnpm studio:mcp                 # run headless native MCP stdio server
```

## License

MPL-2.0 ❤ [YunYouJun](https://github.com/YunYouJun)
