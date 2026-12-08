# What is Saier (云绘)?

**云绘 (Saier)** is YunLeFun's dual-track digital painting platform — keeping `saier`, `@saier/*` npm package names, APIs, and project formats consistent across Web and Native.

1. **Web Painting Runtime (`saier` / `@saier/*` + `site/`)**: Built on [PixiJS v8](https://pixijs.com/) and a renderer-agnostic tiled raster engine (`@saier/core`), delivering zero-install browser painting, semantic stroke replay, quick watermark workbench, OAuth 2.1 cloud sync (`auth.yunle.fun` + `storage.yunle.fun`), and collaborative cloud rooms.
2. **Saier Studio Native Desktop (`crates/*` + `apps/macos`)**: A high-throughput Rust + `wgpu` painting studio built for low-latency pen input and AI-native collaboration — shipping prebuilt cross-platform desktop binaries (`Saier.app` / `saier-studio.exe`) alongside a source-buildable native macOS SwiftUI + Metal shell (`apps/macos`), 60s `.saier` autosave, pure-canvas timelapse MP4 export, headless MCP stdio server, and Blender 5.2 LTS live bridge.

## Architecture Overview

> **`saier` — a modern painting runtime spanning Web (`@saier/core` + PixiJS v8) and Native (`Rust + wgpu + MCP`),** synthesizing the painterly feel of SAI, Procreate, and Krita.

In the Web SDK, PixiJS handles viewport pan/zoom/rotate, high-DPI display, layer compositing, GPU filters, and selection overlays, while brush math, sparse tiles, mixing, masks, and undo reside in the Pixi-agnostic `@saier/core` engine. On desktop, `Saier Studio` executes raster/vector compute and the MVCC scene graph natively in Rust + `wgpu`.

For architecture details, see the [Design Overview](/design/) and [Native Engine Architecture](/design/native-engine).

## Packages & Native Crates

| Package / Crate                                                               | Description                                                                                    |
| ----------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| [`saier`](https://github.com/YunYouJun/saier/tree/main/packages/saier)        | Umbrella library: painter, board, brush, eraser, layers, history                               |
| [`@saier/core`](https://github.com/YunYouJun/saier/tree/main/packages/core)   | Pixi-agnostic raster engine (brush / tiled surface / mixing / document / undo / input)         |
| [`@saier/pixi`](https://github.com/YunYouJun/saier/tree/main/packages/pixi)   | PixiJS v8 backends (`RenderTexture` + tile) and viewport controls                              |
| [`@saier/vue`](https://github.com/YunYouJun/saier/tree/main/packages/vue)     | Vue 3 UI controls (toolbar / options / layer panel / brush studio & marketplace)               |
| [`@saier/shodo`](https://github.com/YunYouJun/saier/tree/main/packages/shodo) | Experimental Japanese-calligraphy stroke engine                                                |
| [`crates/*`](https://github.com/YunYouJun/saier/tree/main/crates)             | Rust native engine (`saier-{scene,brush,command,gpu,mcp,storage,timelapse,studio,studio-ffi}`) |
| [`apps/macos`](https://github.com/YunYouJun/saier/tree/main/apps/macos)       | Native macOS SwiftUI + AppKit + Metal desktop shell                                            |

## Core Highlights

- ⚡ **Dual-Track Platform** — sketch immediately in the browser or download native macOS / Windows desktop clients
- 📦 **PixiJS v8 + Tiled Raster Core** — 256×256 tile undo, real eraser, lock alpha, clipping layers, luminance layer masks
- 🖌️ **Brush & Mixing Feel** — pressure curves, SAI2 dual stabilizer, wet watercolor dilution, smudge, paper grain, `.myb` / `.abr` / `.saierbrush`
- 🎬 **Recording & Timelapse** — Web `saier.stroke-log.v1` replay + Desktop commit-driven MP4/MOV timelapse export
- 🤖 **MCP + Blender 5.2 Bridge** — JSON-RPC MCP primitives, `proposal/*` shadow branches, and live Blender camera/depth sync

## Next Steps

- [Saier vs. SAI / Procreate / Krita](/en/guide/comparisons) — cross-platform reach, ~9 MB footprint, macOS native UI & MCP comparison
- [Download Saier Studio](/en/guide/download) — macOS / Windows binaries and SHA-256 verification
- [Saier Studio Desktop Guide](/en/guide/studio-guide) — keymaps, `.saier` autosave, PSD I/O & timelapse export
- [MCP AI Collaboration Guide](/en/guide/mcp-agent) — wire `saier-studio mcp-stdio` into Claude Desktop / Cursor / Codex CLI
- [Features & Showcase](/en/guide/features) — complete feature overview
- [Getting Started](/en/guide/getting-started) — install the Web SDK or develop the monorepo
