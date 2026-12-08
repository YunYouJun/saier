---
layout: home

hero:
  name: "Saier"
  text: "云绘 · Native-First Painting Studio"
  tagline: ~9 MB Pure-Rust Native Studio (Zero Electron) + 21-Tool Native MCP AI Collaboration + Blender 5.2 Live Bridge (plus a lightweight Web Preview).
  image:
    src: https://yunlefun-cos-1253292018.cos.ap-shanghai.myqcloud.com/desktop/app-icons/v1/pixi-painter.webp
    alt: Saier Studio
  actions:
    - theme: brand
      text: Download Studio
      link: /en/guide/download
    - theme: alt
      text: Get Started
      link: /en/guide/getting-started
    - theme: alt
      text: Web Preview (Beta)
      link: https://saier.yunle.fun
    - theme: alt
      text: GitHub
      link: https://github.com/YunYouJun/saier

features:
  - icon: 🪶
    title: ~9 MB Ultra-Light Native Binary
    details: ~9.6 MB macOS .dmg, ~8.7 MB Windows .zip, and ~4 MB headless CLI — pure Rust + wgpu with zero Electron/Chromium bloat or bundled FFmpeg for instant cold start.
  - icon: 🤖
    title: Native MCP AI Collaboration
    details: Built-in saier-studio mcp-stdio exposes 21 native JSON-RPC 2.0 tools for Claude / Cursor / Codex with MVCC proposal/* shadow branches, split-curtain review & single-step Cmd/Ctrl+Z undo.
  - icon: ⚡
    title: Rust + wgpu Native Engine
    details: Linear 16-bit sparse tile pool, native SDL3 tablet pen input, 60s SQLite .saier autosave, multi-layer PSD I/O, plus 0.25px delta trajectory recording & ultra-compact pure-canvas MP4/MOV export.
  - icon: 🖌️
    title: Painterly Feel & Open Brushes
    details: SAI2 dual-mode pull-string stabilizer (S-1..S-7), wet watercolor mixing, smudge, paper grain, .saierbrush / .myb / .abr import & SAI2 / CSP / PS keymaps.
  - icon: 🎨
    title: PixiJS v8 Web Preview (In Progress)
    details: Zero-install browser preview & @saier/* frontend SDK demo with basic brushes, Watermark Lab, IndexedDB recovery, and collaborative rooms; use the Desktop Studio for the full painting workflow.
  - icon: 🧊
    title: Blender 5.2 Live Bridge
    details: ~10 KB pure Python stdlib extension syncing live 3D camera perspective guides and viewport / Freestyle / depth passes.
---

<div class="saier-home-showcase">
  <ClientOnly>
    <SaierHeroShowcase />
  </ClientOnly>
</div>

## Desktop Studio vs Web Preview

::: tip Recommended: Start with the Desktop Studio
Active development is focused on the **native desktop client (Saier Studio)** for full professional painting, native MCP AI collaboration, and 3D workflows. The Web version ([`saier.yunle.fun`](https://saier.yunle.fun)) serves as a zero-install preview and `@saier/*` frontend SDK demo while remaining under active polish.
:::

| Dimension                 | Desktop Studio (`Saier Studio` · Recommended)                                                                                                                                   | Web Preview (`Beta` · In Progress)                                                                                  |
| ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| **Positioning & Status**  | Flagship native painting studio — feature-complete and actively updated                                                                                                         | Zero-install lightweight browser preview & `@saier/*` frontend SDK demo; some capabilities still catching up        |
| **Engine & Distribution** | Pure Rust + `wgpu` (native macOS SwiftUI / cross-platform SDL3), ~9 MB download, zero Electron                                                                                  | PixiJS v8 + `@saier/core` / `@saier/pixi`, runs directly in the browser                                             |
| **Core Painting**         | Native tablet pressure, Linear 16-bit sparse tiles, SAI2 dual-mode stabilizer (`S-1..S-7`), wet watercolor mixing, smudge, paper grain & `.saierbrush` / `.myb` / `.abr` import | Core brush family, experimental calligraphy engine (`/shodo`), viewport zoom/rotate gestures & custom brush mapping |
| **AI & 3D Ecosystem**     | Built-in `saier-studio mcp-stdio` (21 native tools + MVCC shadow-branch review) and Blender 5.2 LTS live bridge                                                                 | Local native MCP and Blender live bridge are not included                                                           |
| **Projects & Utilities**  | Incremental SQLite `.saier` saves, 60s autosave, multi-layer PSD import/export & pure-canvas timelapse MP4/MOV export                                                           | IndexedDB local draft recovery, OAuth 2.1 cloud sync, shared rooms & Watermark Lab                                  |
| **Direct Links**          | [Download Studio](/en/guide/download) · [Desktop Guide](/en/guide/studio-guide)                                                                                                 | [Open Web Preview](https://saier.yunle.fun)                                                                         |

[View the full feature matrix →](/en/guide/features)

## Web SDK Quick Start

**云绘** is the Chinese product name; **Saier** remains the English and open-source project name (`saier` and `@saier/*` packages).

```bash
pnpm add saier
```

```ts
import { createPainter } from 'saier'

const painter = createPainter({
  view: document.querySelector('#canvas') as HTMLCanvasElement,
  size: { width: 768, height: 768 },
})

await painter.init()
painter.useTool('brush')
```

## Explore the Docs

- 💻 [Download Saier Studio](/en/guide/download) — macOS / Windows binaries, CLI/MCP, Blender 5.2 bridge & SHA-256 verification
- 🖥️ [Saier Studio Desktop Guide](/en/guide/studio-guide) — SAI2/CSP/PS keymaps, `.saier` autosave, PSD I/O & timelapse export
- 🤖 [MCP AI Collaboration Guide](/en/guide/mcp-agent) — connect Claude Desktop / Cursor / Codex CLI with MVCC shadow branches
- 🧊 [Blender 5.2 Live Bridge Guide](/en/guide/blender-bridge) — extension install, live viewport/Freestyle passes & perspective guides
- ✨ [Features & Showcase](/en/guide/features) — full Web + Native feature matrix
- ⚖️ [vs. SAI / Procreate / Krita](/en/guide/comparisons) — cross-platform reach, ~9 MB performance, macOS native UI & MCP comparison
- 🗺️ [Roadmap (P0–P15)](/design/roadmap) · [Native Engine (Rust + wgpu + MCP)](/design/native-engine) · [Release Engineering](/design/release-engineering)
