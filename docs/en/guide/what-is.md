# What is Saier?

**Saier** is YunLeFun's open-source digital painting ecosystem built around two purposefully separate engine tracks — keeping `saier`, `@saier/*` npm package names, APIs, and project formats consistent:

1. **Saier Studio Flagship Desktop (`crates/*` + `apps/macos` + `apps/windows`)**: The primary high-throughput **Rust + `wgpu`** illustration studio for low-latency pen sessions and AI-native collaboration. Ships native macOS SwiftUI + AppKit + Metal (`Saier.app`) and self-contained Windows WinUI 3 + Fluent 2 + DX12 (`SaierWin.exe`) flagship shells, with 60s `.saier` autosave, `0.25px` trajectory recording & pure-canvas video export, a 22-tool headless MCP stdio server, and the ~10 KB Blender 5.2 LTS live bridge.
2. **Saier Web Independent Engine & SDK (`saier` / `@saier/*` + `site/`)**: A separate **TypeScript + [PixiJS v8](https://pixijs.com/) + `@saier/core`** browser engine built specifically for zero-install online sketching, Quick Watermark Workbench (`/watermark-lab`), OAuth 2.1 cloud sync (`auth.yunle.fun` + `storage.yunle.fun`), multiplayer rooms, and embedding a painting canvas into web apps via npm.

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
- 🎬 **Recording & Timelapse** — Unified `saier.trajectory.v1` (`.saier.trajectory.json`) cross-platform replay/redraw + Desktop commit-driven MP4/MOV timelapse export
- 🤖 **MCP + Blender 5.2 Bridge** — JSON-RPC MCP primitives, `proposal/*` shadow branches, and live Blender camera/depth sync

## Next Steps

- [Software Comparisons](/en/guide/comparisons) — SAI2 / CSP / Photoshop / Krita / Procreate trade-offs & memory benchmark
- [Download Saier Studio](/en/guide/download) — macOS / Windows binaries and SHA-256 verification
- [Saier Studio Desktop Guide](/en/guide/studio-guide) — keymaps, `.saier` autosave, PSD I/O & timelapse export
- [MCP AI Collaboration Guide](/en/guide/mcp-agent) — wire `saier-studio mcp-stdio` into Claude Desktop / Cursor / Codex CLI
- [Features & Showcase](/en/guide/features) — complete feature overview
- [Getting Started](/en/guide/getting-started) — install the Web SDK or develop the monorepo
